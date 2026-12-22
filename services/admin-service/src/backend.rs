//! Cross-service clients used by the admin console.
//!
//! The admin service never touches another service's schema: moderation data
//! comes from trust-safety and account status from identity, both through
//! their internal APIs. The traits let tests run without those services.

use async_trait::async_trait;
use uuid::Uuid;

use chummatag_common::ApiError;
use chummatag_contracts::{
    AppealView, CreateRestrictionAdminRequest, ModerationReport, ReportEvidenceView,
    ResolveAppealAdminRequest, ResolveReportAdminRequest, RestrictionView,
};

/// What the console needs from the trust-safety service.
#[async_trait]
pub trait ModerationApi: Send + Sync {
    async fn list_reports(
        &self,
        status: &str,
        search: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ModerationReport>, ApiError>;
    async fn get_report(&self, report_id: Uuid) -> Result<ModerationReport, ApiError>;
    async fn report_evidence(&self, report_id: Uuid) -> Result<Vec<ReportEvidenceView>, ApiError>;
    /// Fetch evidence bytes on behalf of `actor_id`; the trust-safety service
    /// records the access in the chain of custody.
    async fn evidence_content(
        &self,
        evidence_id: Uuid,
        actor_id: Uuid,
    ) -> Result<EvidenceContent, ApiError>;
    async fn resolve_report(
        &self,
        report_id: Uuid,
        request: &ResolveReportAdminRequest,
    ) -> Result<(), ApiError>;
    async fn create_restriction(
        &self,
        request: &CreateRestrictionAdminRequest,
    ) -> Result<RestrictionView, ApiError>;
    async fn user_restrictions(&self, user_id: Uuid) -> Result<Vec<RestrictionView>, ApiError>;
    async fn list_appeals(&self, status: &str) -> Result<Vec<AppealView>, ApiError>;
    async fn resolve_appeal(
        &self,
        appeal_id: Uuid,
        request: &ResolveAppealAdminRequest,
    ) -> Result<(), ApiError>;
}

/// What the console needs from the identity service.
#[async_trait]
pub trait IdentityAdmin: Send + Sync {
    async fn account_status(&self, user_id: Uuid) -> Result<AccountStatus, ApiError>;
    async fn set_status(
        &self,
        user_id: Uuid,
        status: &str,
        reason: Option<&str>,
    ) -> Result<(), ApiError>;
}

/// Evidence bytes plus the metadata needed to serve them safely.
#[derive(Debug, Clone)]
pub struct EvidenceContent {
    pub mime: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
}

/// Small view of the identity account state shown on the user page.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AccountStatus {
    pub status: String,
    #[serde(default)]
    pub adult_verified: bool,
}

// ---------------------------------------------------------------------------
// HTTP implementations
// ---------------------------------------------------------------------------

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("http client")
}

async fn expect_ok(resp: reqwest::Response, what: &str) -> Result<reqwest::Response, ApiError> {
    let status = resp.status();
    if status.is_success() {
        Ok(resp)
    } else if status == reqwest::StatusCode::NOT_FOUND {
        Err(ApiError::not_found(format!("{what}: not found")))
    } else {
        Err(ApiError::unavailable(format!(
            "{what}: upstream returned {status}"
        )))
    }
}

pub struct HttpModerationApi {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpModerationApi {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("TRUST_SAFETY_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }
}

#[async_trait]
impl ModerationApi for HttpModerationApi {
    async fn list_reports(
        &self,
        status: &str,
        search: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ModerationReport>, ApiError> {
        let limit = limit.to_string();
        let offset = offset.to_string();
        let mut params: Vec<(&str, &str)> =
            vec![("status", status), ("limit", &limit), ("offset", &offset)];
        if !search.is_empty() {
            params.push(("search", search));
        }
        let resp = self
            .client
            .get(self.url("/internal/reports"))
            .query(&params)
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "reports")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("reports: bad body: {e}")))
    }

    async fn get_report(&self, report_id: Uuid) -> Result<ModerationReport, ApiError> {
        let resp = self
            .client
            .get(self.url(&format!("/internal/reports/{report_id}")))
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "report")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("report: bad body: {e}")))
    }

    async fn report_evidence(&self, report_id: Uuid) -> Result<Vec<ReportEvidenceView>, ApiError> {
        let resp = self
            .client
            .get(self.url(&format!("/internal/reports/{report_id}/evidence")))
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "evidence")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("evidence: bad body: {e}")))
    }

    async fn evidence_content(
        &self,
        evidence_id: Uuid,
        actor_id: Uuid,
    ) -> Result<EvidenceContent, ApiError> {
        let resp = self
            .client
            .get(self.url(&format!("/internal/evidence/{evidence_id}")))
            .query(&[("actor_id", actor_id.to_string())])
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        let resp = expect_ok(resp, "evidence content").await?;
        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let sha256 = resp
            .headers()
            .get("x-evidence-sha256")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::unavailable(format!("evidence content: bad body: {e}")))?
            .to_vec();
        Ok(EvidenceContent {
            mime,
            sha256,
            bytes,
        })
    }

    async fn resolve_report(
        &self,
        report_id: Uuid,
        request: &ResolveReportAdminRequest,
    ) -> Result<(), ApiError> {
        let resp = self
            .client
            .post(self.url(&format!("/internal/reports/{report_id}/resolve")))
            .header("x-internal-token", &self.internal_token)
            .json(request)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "resolve report").await?;
        Ok(())
    }

    async fn create_restriction(
        &self,
        request: &CreateRestrictionAdminRequest,
    ) -> Result<RestrictionView, ApiError> {
        let resp = self
            .client
            .post(self.url("/internal/restrictions"))
            .header("x-internal-token", &self.internal_token)
            .json(request)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "create restriction")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("restriction: bad body: {e}")))
    }

    async fn user_restrictions(&self, user_id: Uuid) -> Result<Vec<RestrictionView>, ApiError> {
        let resp = self
            .client
            .get(self.url(&format!("/internal/users/{user_id}/restrictions")))
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        let body: chummatag_contracts::RestrictionListResponse = expect_ok(resp, "restrictions")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("restrictions: bad body: {e}")))?;
        Ok(body.restrictions)
    }

    async fn list_appeals(&self, status: &str) -> Result<Vec<AppealView>, ApiError> {
        let resp = self
            .client
            .get(self.url("/internal/appeals"))
            .query(&[("status", status)])
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        let body: chummatag_contracts::AppealListResponse = expect_ok(resp, "appeals")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("appeals: bad body: {e}")))?;
        Ok(body.appeals)
    }

    async fn resolve_appeal(
        &self,
        appeal_id: Uuid,
        request: &ResolveAppealAdminRequest,
    ) -> Result<(), ApiError> {
        let resp = self
            .client
            .post(self.url(&format!("/internal/appeals/{appeal_id}/resolve")))
            .header("x-internal-token", &self.internal_token)
            .json(request)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("trust-safety unreachable: {e}")))?;
        expect_ok(resp, "resolve appeal").await?;
        Ok(())
    }
}

pub struct HttpIdentityAdmin {
    client: reqwest::Client,
    base_url: String,
    internal_token: String,
}

impl HttpIdentityAdmin {
    pub fn new(base_url: impl Into<String>, internal_token: impl Into<String>) -> Self {
        Self {
            client: client(),
            base_url: base_url.into(),
            internal_token: internal_token.into(),
        }
    }

    pub fn from_env(internal_token: &str) -> Option<Self> {
        std::env::var("IDENTITY_SERVICE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .map(|url| Self::new(url, internal_token))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }
}

#[async_trait]
impl IdentityAdmin for HttpIdentityAdmin {
    async fn account_status(&self, user_id: Uuid) -> Result<AccountStatus, ApiError> {
        let resp = self
            .client
            .get(self.url(&format!("/internal/users/{user_id}/status")))
            .header("x-internal-token", &self.internal_token)
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("identity unreachable: {e}")))?;
        expect_ok(resp, "account status")
            .await?
            .json()
            .await
            .map_err(|e| ApiError::unavailable(format!("account status: bad body: {e}")))
    }

    async fn set_status(
        &self,
        user_id: Uuid,
        status: &str,
        reason: Option<&str>,
    ) -> Result<(), ApiError> {
        let resp = self
            .client
            .post(self.url(&format!("/internal/users/{user_id}/status")))
            .header("x-internal-token", &self.internal_token)
            .json(&chummatag_contracts::InternalSetStatusRequest {
                status: status.to_string(),
                reason: reason.map(str::to_string),
            })
            .send()
            .await
            .map_err(|e| ApiError::unavailable(format!("identity unreachable: {e}")))?;
        expect_ok(resp, "set account status").await?;
        Ok(())
    }
}
