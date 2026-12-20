//! Blocking HTTP transport for the ChummaTag API.
//!
//! Requests run on Rune's worker pool (see `Latest` in `state`), so the UI
//! thread never blocks on the network. A 401 with a stored refresh token is
//! transparently refreshed and retried once.

use std::time::Duration;

use serde_json::Value;

/// Default API endpoint: the Android emulator reaches the host loopback at
/// 10.0.2.2; desktop builds talk to localhost. The sign-in screen lets you
/// override it (for a phone on the same LAN, for example).
#[cfg(target_os = "android")]
pub const DEFAULT_API_BASE: &str = "http://10.0.2.2:18080";
#[cfg(not(target_os = "android"))]
pub const DEFAULT_API_BASE: &str = "http://127.0.0.1:18080";

#[derive(Clone, Debug, Default)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
}

/// One HTTP call queued by a screen.
#[derive(Clone, Debug)]
pub struct PendingCall {
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
    /// When true the response is raw bytes (media), not JSON.
    pub raw: bool,
}

impl PendingCall {
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: "GET",
            path: path.into(),
            body: None,
            raw: false,
        }
    }
    /// GET whose response body is bytes (an attachment / media file).
    pub fn bytes(path: impl Into<String>) -> Self {
        Self {
            method: "GET",
            path: path.into(),
            body: None,
            raw: true,
        }
    }
    pub fn post(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: "POST",
            path: path.into(),
            body: Some(body),
            raw: false,
        }
    }
    pub fn put(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: "PUT",
            path: path.into(),
            body: Some(body),
            raw: false,
        }
    }
    pub fn patch(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: "PATCH",
            path: path.into(),
            body: Some(body),
            raw: false,
        }
    }
    pub fn delete(path: impl Into<String>) -> Self {
        Self {
            method: "DELETE",
            path: path.into(),
            body: None,
            raw: false,
        }
    }
    /// DELETE with a JSON body (the account-deletion confirmation).
    pub fn delete_with_body(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: "DELETE",
            path: path.into(),
            body: Some(body),
            raw: false,
        }
    }
}

/// Everything one batch of calls needs, owned so the worker thread can use it.
#[derive(Clone, Debug, Default)]
pub struct RequestContext {
    pub base_url: String,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub calls: Vec<PendingCall>,
}

#[derive(Clone, Debug)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Value,
    /// Raw response bytes for [`PendingCall::bytes`] calls.
    pub bytes: Option<Vec<u8>>,
    /// Freshly refreshed tokens, when a 401 triggered a refresh.
    pub tokens: Option<Tokens>,
}

impl ApiResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The server's `{"error": {"code","message"}}` message, or a fallback.
    pub fn error_message(&self) -> String {
        self.body
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("Request failed (HTTP {})", self.status))
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()
}

/// Run every call in order. Stops at the first transport error.
pub fn execute_batch(context: RequestContext) -> Vec<Result<ApiResponse, String>> {
    context
        .calls
        .iter()
        .map(|call| execute(&context, call))
        .collect()
}

fn execute(context: &RequestContext, call: &PendingCall) -> Result<ApiResponse, String> {
    let first = execute_once(context, call, context.access_token.as_deref())?;
    if first.status != 401 {
        return Ok(first);
    }
    let Some(refresh) = context.refresh_token.as_deref() else {
        return Ok(first);
    };
    let tokens = match refresh_tokens(&context.base_url, refresh) {
        Ok(tokens) => tokens,
        Err(_) => return Ok(first),
    };
    let mut retried = execute_once(context, call, Some(&tokens.access_token))?;
    retried.tokens = Some(tokens);
    Ok(retried)
}

fn execute_once(
    context: &RequestContext,
    call: &PendingCall,
    access_token: Option<&str>,
) -> Result<ApiResponse, String> {
    let url = format!("{}{}", context.base_url.trim_end_matches('/'), call.path);
    let mut request = agent().request(call.method, &url);
    if let Some(token) = access_token {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    let response = match &call.body {
        Some(body) => request.send_json(body.clone()),
        None => request.call(),
    };
    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(err) => return Err(format!("Network error: {err}")),
    };
    let status = response.status();
    if call.raw {
        use std::io::Read;
        let mut reader = response.into_reader();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .map_err(|err| err.to_string())?;
        return Ok(ApiResponse {
            status,
            body: Value::Null,
            bytes: Some(bytes),
            tokens: None,
        });
    }
    let text = response.into_string().map_err(|err| err.to_string())?;
    let body = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(ApiResponse {
        status,
        body,
        bytes: None,
        tokens: None,
    })
}

fn refresh_tokens(base_url: &str, refresh_token: &str) -> Result<Tokens, String> {
    let url = format!("{}/v1/auth/refresh", base_url.trim_end_matches('/'));
    let response = agent()
        .post(&url)
        .send_json(serde_json::json!({ "refresh_token": refresh_token }))
        .map_err(|err| err.to_string())?;
    let body: Value = response.into_json().map_err(|err| err.to_string())?;
    let access = body["access_token"]
        .as_str()
        .ok_or("missing access token")?;
    Ok(Tokens {
        access_token: access.to_string(),
        refresh_token: body["refresh_token"]
            .as_str()
            .unwrap_or(refresh_token)
            .to_string(),
    })
}
