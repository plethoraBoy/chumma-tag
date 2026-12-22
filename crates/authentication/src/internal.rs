//! Service-to-service authentication. Internal routes are never exposed
//! through the public gateway. Each calling service presents its own
//! credential (never a single shared token), and every group of internal
//! routes requires a scope that the receiver grants to that caller only.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use chummatag_common::ApiError;
use chummatag_config::Settings;

use crate::otp::constant_time_eq;

/// Header carrying the caller's internal credential. The gateway strips it
/// from every inbound request.
pub const INTERNAL_TOKEN_HEADER: &str = "x-internal-token";

/// A capability an internal caller may exercise. Receivers declare the scope
/// required by each group of internal routes and grant it per caller.
pub type Scope = &'static str;

/// The authenticated service behind an internal request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalCaller {
    pub service: String,
}

#[derive(Debug, Clone)]
struct Credential {
    service: String,
    token: String,
    scopes: Vec<Scope>,
}

/// The credentials a service accepts on its internal routes, with the scopes
/// granted to each caller.
#[derive(Debug, Clone, Default)]
pub struct InternalAuth {
    credentials: Arc<Vec<Credential>>,
}

impl InternalAuth {
    /// Build an inbound credential set. Caller names and tokens must be
    /// unique: a token that identifies two services could never be
    /// authorized unambiguously.
    pub fn new(
        credentials: impl IntoIterator<Item = (impl Into<String>, impl Into<String>, Vec<Scope>)>,
    ) -> Result<Self, anyhow::Error> {
        let mut out: Vec<Credential> = Vec::new();
        for (service, token, scopes) in credentials {
            let service = service.into();
            let token = token.into();
            if service.trim().is_empty() {
                anyhow::bail!("internal credential has an empty caller name");
            }
            if token.is_empty() {
                anyhow::bail!("internal credential for {service} is empty");
            }
            if out.iter().any(|credential| credential.service == service) {
                anyhow::bail!("duplicate internal credential for {service}");
            }
            if out.iter().any(|credential| credential.token == token) {
                anyhow::bail!("{service} reuses another caller's internal credential");
            }
            out.push(Credential {
                service,
                token,
                scopes,
            });
        }
        Ok(Self {
            credentials: Arc::new(out),
        })
    }

    /// Build one service's inbound credential set from configuration.
    ///
    /// `callers` is the service's ACL: each entry names a caller and the
    /// scopes its internal routes grant that caller. A caller without a
    /// configured credential is skipped, so its requests fail closed (401).
    pub fn from_settings(settings: &Settings, callers: &[(&str, &[Scope])]) -> Self {
        let credentials: Vec<_> = callers
            .iter()
            .filter_map(|(caller, scopes)| {
                match settings.internal_credential(caller) {
                    Some(token) => Some((caller.to_string(), token.to_string(), scopes.to_vec())),
                    None => {
                        tracing::error!(
                            caller,
                            "no internal credential configured; calls from this service will be rejected"
                        );
                        None
                    }
                }
            })
            .collect();
        Self::new(credentials).unwrap_or_else(|err| {
            tracing::error!(error = %err, "invalid internal credential configuration");
            Self::default()
        })
    }

    /// Middleware state for one scope.
    pub fn gate(&self, scope: Scope) -> InternalGate {
        InternalGate {
            auth: self.clone(),
            scope,
        }
    }
}

/// A scope bound to the credential set that may exercise it.
#[derive(Debug, Clone)]
pub struct InternalGate {
    auth: InternalAuth,
    scope: Scope,
}

/// Require `scope` on every route of `routes`. Compose one call per scope
/// group, for example:
///
/// ```ignore
/// with_internal_scope(Router::new().route(...), &auth, "profile:read")
/// ```
pub fn with_internal_scope<S>(routes: Router<S>, auth: &InternalAuth, scope: Scope) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    routes.route_layer(axum::middleware::from_fn_with_state(
        auth.gate(scope),
        require_internal,
    ))
}

pub async fn require_internal(
    State(gate): State<InternalGate>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let provided = req
        .headers()
        .get(INTERNAL_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if provided.is_empty() {
        return Err(ApiError::unauthorized(
            "missing internal service credential",
        ));
    }

    // Compare against every credential without an early exit so the time
    // taken does not reveal which caller matched.
    let mut matched: Option<&Credential> = None;
    for credential in gate.auth.credentials.iter() {
        if constant_time_eq(provided.as_bytes(), credential.token.as_bytes()) {
            matched = Some(credential);
        }
    }
    let Some(credential) = matched else {
        return Err(ApiError::unauthorized(
            "invalid internal service credential",
        ));
    };
    if !credential.scopes.contains(&gate.scope) {
        return Err(ApiError::forbidden(
            "internal credential is not scoped for this operation",
        ));
    }

    req.extensions_mut().insert(InternalCaller {
        service: credential.service.clone(),
    });
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::Extension;
    use tower::ServiceExt;

    const READ: Scope = "chat:read";
    const WRITE: Scope = "chat:write";

    fn auth() -> InternalAuth {
        InternalAuth::new([
            ("chat-service", "chat-secret", vec![READ]),
            ("matching-service", "matching-secret", vec![READ, WRITE]),
        ])
        .unwrap()
    }

    fn app(auth: InternalAuth, scope: Scope) -> Router {
        with_internal_scope(
            Router::new().route(
                "/",
                get(|caller: Option<Extension<InternalCaller>>| async move {
                    caller.map(|caller| caller.0.service).unwrap_or_default()
                }),
            ),
            &auth,
            scope,
        )
    }

    async fn call(app: Router, token: Option<&str>) -> (StatusCode, String) {
        let mut request = Request::builder().uri("/");
        if let Some(token) = token {
            request = request.header(INTERNAL_TOKEN_HEADER, token);
        }
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn a_scoped_credential_is_accepted_and_identified() {
        let (status, caller) = call(app(auth(), READ), Some("matching-secret")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(caller, "matching-service");

        let (status, caller) = call(app(auth(), READ), Some("chat-secret")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(caller, "chat-service");
    }

    #[tokio::test]
    async fn a_valid_credential_without_the_scope_is_forbidden() {
        let (status, _) = call(app(auth(), WRITE), Some("chat-secret")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(app(auth(), WRITE), Some("matching-secret")).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn missing_unknown_and_empty_credentials_are_unauthorized() {
        for token in [None, Some("wrong-secret"), Some(""), Some("chat-secret ")] {
            let (status, _) = call(app(auth(), READ), token).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "token {token:?}");
        }
    }

    #[test]
    fn duplicate_callers_and_tokens_are_rejected() {
        assert!(InternalAuth::new([
            ("chat-service", "one", vec![READ]),
            ("chat-service", "two", vec![READ]),
        ])
        .is_err());
        assert!(InternalAuth::new([
            ("chat-service", "same", vec![READ]),
            ("matching-service", "same", vec![READ]),
        ])
        .is_err());
        assert!(InternalAuth::new([("chat-service", "", vec![READ])]).is_err());
    }
}
