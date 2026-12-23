//! Admin console handlers: TOTP login, dashboard, moderation queue, appeals,
//! user restrictions, account status changes and audit log.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{Html as AxumHtml, IntoResponse, Redirect, Response};
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::json;
use sha2::Digest;
use uuid::Uuid;

use chummatag_authentication::{totp, verify_password};
use chummatag_common::{
    validation::{self, FieldLimits, TextPurpose},
    ApiError, ApiForm,
};
use chummatag_contracts::{
    AppealView, CreateRestrictionAdminRequest, ModerationReport, ResolveAppealAdminRequest,
    ResolveReportAdminRequest, RestrictionRequest, RestrictionView,
};

use crate::backend::AccountStatus;
use crate::html::{self, badge, escape};
use crate::session::{self, AdminUser};
use crate::AppState;

/// Raw row from `platform.audit_logs`.
type AuditLogRow = (
    String,
    String,
    Option<String>,
    serde_json::Value,
    DateTime<Utc>,
);

/// Raw row from `platform.admin_accounts`.
type AdminAccountRow = (String, String, String, String, Option<DateTime<Utc>>);

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

pub enum AdminError {
    Api(ApiError),
    Page(StatusCode, String),
}

impl std::fmt::Debug for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdminError::Api(err) => write!(f, "AdminError::Api({err:?})"),
            AdminError::Page(status, message) => {
                write!(f, "AdminError::Page({status}, {message:?})")
            }
        }
    }
}

impl From<ApiError> for AdminError {
    fn from(err: ApiError) -> Self {
        AdminError::Api(err)
    }
}

impl From<sqlx::Error> for AdminError {
    fn from(err: sqlx::Error) -> Self {
        AdminError::Api(ApiError::from(err))
    }
}

impl IntoResponse for AdminError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            AdminError::Api(ApiError::Internal(err)) => {
                tracing::error!(error = %err, "admin internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong on our side.".to_string(),
                )
            }
            AdminError::Api(err) => (err.status(), err.to_string()),
            AdminError::Page(status, message) => (status, message),
        };
        (status, html::error_page(status, &message)).into_response()
    }
}

fn check_csrf(admin: &AdminUser, csrf: &str) -> Result<(), AdminError> {
    if admin.csrf == csrf {
        Ok(())
    } else {
        Err(AdminError::Page(
            StatusCode::FORBIDDEN,
            "Invalid form token. Reload the page and try again.".into(),
        ))
    }
}

fn require_moderate(admin: &AdminUser) -> Result<(), AdminError> {
    if admin.role.can_moderate() {
        Ok(())
    } else {
        Err(AdminError::Page(
            StatusCode::FORBIDDEN,
            "Your role cannot perform moderation actions.".into(),
        ))
    }
}

async fn audit(
    pool: &sqlx::PgPool,
    actor_id: Uuid,
    actor_email: &str,
    action: &str,
    target: Option<String>,
    details: serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO platform.audit_logs (id, actor_id, actor_email, action, target, details)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(actor_id)
    .bind(actor_email)
    .bind(action)
    .bind(target)
    .bind(details)
    .execute(pool)
    .await?;
    Ok(())
}

fn parse_expiry(input: Option<String>) -> Result<Option<DateTime<Utc>>, AdminError> {
    let Some(raw) = input
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let naive = NaiveDateTime::parse_from_str(&raw, "%Y-%m-%dT%H:%M")
        .map_err(|_| AdminError::Page(StatusCode::BAD_REQUEST, "Invalid expiry date.".into()))?;
    let expiry = Utc.from_utc_datetime(&naive);
    if expiry <= Utc::now() {
        return Err(AdminError::Page(
            StatusCode::BAD_REQUEST,
            "Expiry must be a future date and time in UTC.".into(),
        ));
    }
    Ok(Some(expiry))
}

// ---------------------------------------------------------------------------
// Login / logout
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LoginForm {
    pub email: String,
    pub password: String,
    pub mfa_code: String,
}

pub async fn login_page() -> AxumHtml<String> {
    html::login_page(None)
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiForm(form): ApiForm<LoginForm>,
) -> Response {
    match login_inner(&state, form, &headers).await {
        Ok(cookie) => {
            let mut response = Redirect::to("/admin").into_response();
            if let Ok(value) = HeaderValue::from_str(&cookie) {
                response.headers_mut().insert(header::SET_COOKIE, value);
            }
            response
        }
        Err(message) => {
            (StatusCode::UNAUTHORIZED, html::login_page(Some(&message))).into_response()
        }
    }
}

fn client_ip(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-client-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 64)
        .map(str::to_string)
}

async fn record_login_attempt(
    pool: &sqlx::PgPool,
    ip: Option<&str>,
    email_hash: &str,
    succeeded: bool,
) {
    let Some(ip) = ip else { return };
    let _ = sqlx::query(
        "INSERT INTO platform.admin_login_attempts (id, client_ip, email_hash, succeeded)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(ip)
    .bind(email_hash)
    .bind(succeeded)
    .execute(pool)
    .await;
}

async fn login_inner(
    state: &AppState,
    form: LoginForm,
    headers: &HeaderMap,
) -> Result<String, String> {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Shape checks only; every failure gets the same generic message so the
    // form never reveals which part was wrong.
    let email = validation::validate_email(&form.email)
        .map_err(|_| "Invalid email, password or code.".to_string())?
        .to_ascii_lowercase();
    if form.password.is_empty() || form.password.chars().count() > 256 {
        return Err("Invalid email, password or code.".into());
    }
    let mfa_code = form.mfa_code.trim();
    if mfa_code.len() != 6 || !mfa_code.chars().all(|c| c.is_ascii_digit()) {
        return Err("Invalid email, password or code.".into());
    }
    // Only a non-reversible hash of the attempted address is stored.
    let email_hash = hex::encode(sha2::Sha256::digest(email.as_bytes()));
    let ip = client_ip(headers);

    // Per-address throttle across accounts: the per-account lockout below does
    // not stop credential stuffing spread over many accounts.
    if let Some(ip) = &ip {
        let failures: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM platform.admin_login_attempts
             WHERE client_ip = $1 AND succeeded = FALSE
               AND created_at > now() - interval '15 minutes'",
        )
        .bind(ip)
        .fetch_one(&state.pool)
        .await
        .unwrap_or(0);
        if failures >= 20 {
            return Err("Too many failed attempts. Try again in a few minutes.".into());
        }
    }

    let row: Option<(Uuid, String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT id, password_hash, mfa_secret, locked_until
         FROM platform.admin_accounts WHERE email = $1 AND status = 'active'",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "admin login lookup failed");
        "Something went wrong.".to_string()
    })?;
    let Some((admin_id, password_hash, mfa_secret, locked_until)) = row else {
        record_login_attempt(&state.pool, ip.as_deref(), &email_hash, false).await;
        return Err("Invalid email, password or code.".into());
    };
    if locked_until
        .map(|until| until > Utc::now())
        .unwrap_or(false)
    {
        record_login_attempt(&state.pool, ip.as_deref(), &email_hash, false).await;
        return Err("Too many failed attempts. Try again in a few minutes.".into());
    }
    let password_ok = verify_password(&form.password, &password_hash);
    let mfa_step = totp::verify_step(&mfa_secret, mfa_code, now_secs);
    if !(password_ok && mfa_step.is_some()) {
        let _ = sqlx::query(
            "UPDATE platform.admin_accounts
             SET failed_attempts = failed_attempts + 1,
                 locked_until = CASE WHEN failed_attempts + 1 >= 5
                    THEN now() + interval '15 minutes' ELSE locked_until END
             WHERE id = $1",
        )
        .bind(admin_id)
        .execute(&state.pool)
        .await;
        record_login_attempt(&state.pool, ip.as_deref(), &email_hash, false).await;
        let _ = audit(
            &state.pool,
            admin_id,
            &email,
            "admin.login_failed",
            None,
            json!({ "password_ok": password_ok, "mfa_ok": mfa_step.is_some() }),
        )
        .await;
        tracing::warn!(
            password_ok,
            mfa_ok = mfa_step.is_some(),
            "failed admin login"
        );
        return Err("Invalid email, password or code.".into());
    }

    // Consume the TOTP step and create the session in one transaction.
    // Matching the secret again closes the race where an offline recovery
    // rotates MFA after the password/TOTP read but before this update. The
    // transaction also ensures recovery cannot revoke sessions and then have
    // a pre-recovery login insert a fresh session after that revocation.
    let step = mfa_step.expect("checked above");
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| "Something went wrong.".to_string())?;
    let updated = sqlx::query(
        "UPDATE platform.admin_accounts
         SET failed_attempts = 0, locked_until = NULL, last_login_at = now(),
             mfa_last_used_step = $2
         WHERE id = $1 AND mfa_secret = $3
           AND (mfa_last_used_step IS NULL OR mfa_last_used_step < $2)",
    )
    .bind(admin_id)
    .bind(step)
    .bind(&mfa_secret)
    .execute(&mut *tx)
    .await
    .map_err(|_| "Something went wrong.".to_string())?;
    if updated.rows_affected() == 0 {
        let _ = tx.rollback().await;
        record_login_attempt(&state.pool, ip.as_deref(), &email_hash, false).await;
        let _ = audit(
            &state.pool,
            admin_id,
            &email,
            "admin.login_rejected",
            None,
            json!({ "reason": "totp_replay_or_mfa_reset" }),
        )
        .await;
        return Err(
            "That authenticator code is no longer valid. Wait for the next code and try again."
                .into(),
        );
    }
    let (_, cookie) =
        session::create_session_in_tx(&mut tx, admin_id, state.settings.app_env.is_production())
            .await
            .map_err(|err| {
                tracing::error!(error = %err, "admin session insert failed");
                "Something went wrong.".to_string()
            })?;
    tx.commit()
        .await
        .map_err(|_| "Something went wrong.".to_string())?;
    record_login_attempt(&state.pool, ip.as_deref(), &email_hash, true).await;
    let _ = audit(
        &state.pool,
        admin_id,
        &email,
        "admin.login",
        None,
        json!({}),
    )
    .await;
    Ok(cookie)
}

#[derive(Deserialize)]
pub struct CsrfForm {
    pub csrf: String,
}

pub async fn logout(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    headers: HeaderMap,
    ApiForm(form): ApiForm<CsrfForm>,
) -> Result<Response, AdminError> {
    check_csrf(&admin, &form.csrf)?;
    if let Some(token) = session::cookie_value(&headers, session::SESSION_COOKIE) {
        session::revoke_session(&state.pool, &token).await?;
    }
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "admin.logout",
        None,
        json!({}),
    )
    .await?;
    let mut response = Redirect::to("/admin/login").into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("chummatag_admin=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"),
    );
    Ok(response)
}

// ---------------------------------------------------------------------------
// Dashboard
// ---------------------------------------------------------------------------

async fn moderation_count(
    state: &AppState,
    kind: &str,
) -> Result<Result<usize, String>, AdminError> {
    let Some(api) = &state.moderation else {
        return Ok(Err("TRUST_SAFETY_SERVICE_URL is not configured".into()));
    };
    let result = match kind {
        "reports" => api
            .list_reports("open", "", 1, 0)
            .await
            .map(|rows| rows.len()),
        _ => api.list_appeals("open").await.map(|rows| rows.len()),
    };
    Ok(result.map_err(|err| err.to_string()))
}

fn stat_card(label: &str, value: &Result<usize, String>) -> String {
    let shown = match value {
        Ok(count) => count.to_string(),
        Err(_) => "n/a".to_string(),
    };
    format!(
        r#"<div class="card"><div class="stat">{shown}</div><div class="muted">{label}</div></div>"#,
        label = escape(label)
    )
}

pub async fn dashboard(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
) -> Result<Response, AdminError> {
    let reports = moderation_count(&state, "reports").await?;
    let appeals = moderation_count(&state, "appeals").await?;
    let audit_count: i64 = sqlx::query_scalar("SELECT count(*) FROM platform.audit_logs")
        .fetch_one(&state.pool)
        .await?;
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM platform.admin_accounts")
        .fetch_one(&state.pool)
        .await?;

    let mut notices = String::new();
    for (what, value) in [("reports", &reports), ("appeals", &appeals)] {
        if let Err(err) = value {
            notices.push_str(&format!(
                r#"<div class="notice error">Could not load {what}: {}</div>"#,
                escape(err)
            ));
        }
    }
    let audit_card = format!(
        r#"<div class="card"><div class="stat">{audit_count}</div><div class="muted">Audit entries</div></div>"#
    );
    let accounts_card = format!(
        r#"<div class="card"><div class="stat">{accounts}</div><div class="muted">Admin accounts</div></div>"#
    );
    let body = format!(
        r#"<h1>Dashboard</h1>{notices}
<div class="grid">{}{}{}{}</div>
<h2>Quick links</h2>
<div class="card">
<p><a href="/admin/reports">Moderation queue</a> · <a href="/admin/appeals">Open appeals</a>
 · <a href="/admin/audit">Audit log</a></p>
<p class="muted">Signed in as {email} ({role}).</p>
</div>"#,
        stat_card("Open reports", &reports),
        stat_card("Open appeals", &appeals),
        audit_card,
        accounts_card,
        email = escape(&admin.email),
        role = escape(admin.role.as_str()),
    );
    Ok(html::page("Dashboard", &admin, &body).into_response())
}

// ---------------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct StatusFilter {
    #[serde(default)]
    pub status: Option<String>,
    /// Free-text search (reports only).
    #[serde(default)]
    pub q: Option<String>,
    /// 1-based page (reports only).
    #[serde(default)]
    pub page: Option<u32>,
}

/// Rows per page in the moderation queue.
const REPORT_PAGE_SIZE: i64 = 25;

/// Percent-encode a query value so user text can be put in links safely.
fn encode_query(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn status_tabs(base: &str, statuses: &[&str], current: &str, search: &str) -> String {
    let q = if search.is_empty() {
        String::new()
    } else {
        format!("&q={}", encode_query(search))
    };
    let mut tabs = String::from(r#"<p class="row" style="gap:8px">"#);
    for status in statuses {
        let class = if *status == current {
            "badge active"
        } else {
            "badge"
        };
        tabs.push_str(&format!(
            r#"<a class="{class}" href="{base}?status={status}{q}">{status}</a> "#,
            status = escape(status)
        ));
    }
    tabs.push_str("</p>");
    tabs
}

/// Previous/Next links that keep the current status and search.
fn pager(base: &str, status: &str, search: &str, page: u32, has_next: bool) -> String {
    if page == 1 && !has_next {
        return String::new();
    }
    let link = |page: u32, label: &str| {
        format!(
            r#"<a class="badge" href="{base}?status={status}&q={q}&page={page}">{label}</a>"#,
            status = encode_query(status),
            q = encode_query(search),
        )
    };
    let mut out = String::from(
        r#"<p class="row" style="gap:8px;align-items:center" role="navigation" aria-label="Pagination">"#,
    );
    if page > 1 {
        out.push_str(&link(page - 1, "Previous"));
    }
    out.push_str(&format!(r#"<span class="muted">Page {page}</span>"#));
    if has_next {
        out.push_str(&link(page + 1, "Next"));
    }
    out.push_str("</p>");
    out
}

fn report_row(admin: &AdminUser, report: &ModerationReport) -> String {
    let form =
        if admin.role.can_moderate() && matches!(report.status.as_str(), "open" | "escalated") {
            format!(
                r#"<form method="post" action="/admin/reports/{id}/resolve">
<input type="hidden" name="csrf" value="{csrf}">
<input type="hidden" name="user_id" value="{target}">
<label>Resolution</label>
<select name="resolution">
<option value="action_taken">Action taken</option>
<option value="dismissed">Dismiss</option>
<option value="escalated">Escalate</option>
</select>
<label>Notes</label>
<input name="notes" placeholder="Stored on the report">
<div class="row">
<div><label>Restriction</label>
<select name="restriction_action">
<option value="">No restriction</option>
<option value="warn">Warn</option>
<option value="restrict_matching">Restrict matching</option>
<option value="restrict_messaging">Restrict messaging</option>
<option value="suspend">Suspend</option>
<option value="ban">Ban</option>
</select></div>
<div><label>Restriction reason</label><input name="restriction_reason"></div>
<div><label>Expires (UTC)</label><input name="expires_at" type="datetime-local"></div>
</div>
<button type="submit">Resolve report</button>
</form>"#,
                id = report.id,
                csrf = escape(&admin.csrf),
                target = report.target_user_id,
            )
        } else {
            String::new()
        };
    let status = format!("{} {}", badge(&report.status), badge(&report.severity));
    format!(
        r#"<tr>
<td><a href="/admin/users/{target}">{target}</a><div class="muted"><a href="/admin/reports/{id}">Details</a></div></td>
<td>{category}<div class="muted">{details}</div></td>
<td>{status}</td>
<td class="muted">{created}</td>
<td style="min-width:260px">{form}</td>
</tr>"#,
        target = report.target_user_id,
        id = report.id,
        category = escape(&report.category.replace('_', " ")),
        details = escape(report.details.as_deref().unwrap_or("")),
        created = report.created_at.format("%Y-%m-%d %H:%M UTC"),
    )
}

pub async fn reports(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Query(filter): Query<StatusFilter>,
) -> Result<Response, AdminError> {
    let status = filter.status.unwrap_or_else(|| "open".into());
    let status = if ["open", "escalated", "resolved", "dismissed", "all"].contains(&status.as_str())
    {
        status
    } else {
        "open".into()
    };
    let search = filter.q.as_deref().unwrap_or("").trim().to_string();
    if search.chars().count() > 100 || search.chars().any(|c| c.is_control()) {
        return Err(AdminError::Page(
            StatusCode::BAD_REQUEST,
            "Search text is too long or contains invalid characters.".into(),
        ));
    }
    let page = filter.page.unwrap_or(1).max(1);
    let offset = i64::from(page - 1) * REPORT_PAGE_SIZE;

    let mut notice = String::new();
    let mut rows = String::new();
    let mut has_next = false;
    match &state.moderation {
        Some(api) => match api
            .list_reports(&status, &search, REPORT_PAGE_SIZE + 1, offset)
            .await
        {
            Ok(mut reports) => {
                has_next = reports.len() as i64 > REPORT_PAGE_SIZE;
                reports.truncate(REPORT_PAGE_SIZE as usize);
                for report in &reports {
                    rows.push_str(&report_row(&admin, report));
                }
                if reports.is_empty() {
                    notice = if search.is_empty() {
                        r#"<div class="notice">No reports match this filter.</div>"#.into()
                    } else {
                        format!(
                            r#"<div class="notice">No reports match “{}”.</div>"#,
                            escape(&search)
                        )
                    };
                }
            }
            Err(err) => {
                notice = format!(
                    r#"<div class="notice error">Could not load reports: {}</div>"#,
                    escape(&err.to_string())
                )
            }
        },
        None => {
            notice = r#"<div class="notice error">TRUST_SAFETY_SERVICE_URL is not configured, so the moderation queue is unavailable.</div>"#.into()
        }
    }

    let search_form = format!(
        r#"<form class="row" method="get" action="/admin/reports" role="search" style="gap:8px;margin:14px 0">
<input type="hidden" name="status" value="{status}">
<div style="flex:1 1 320px"><label for="report-search">Search reports</label>
<input id="report-search" name="q" type="search" value="{q}" placeholder="Category, details or user id"></div>
<button type="submit" style="margin-top:0">Search</button></form>"#,
        status = escape(&status),
        q = escape(&search),
    );

    let body = format!(
        r#"<h1>Reports</h1>
{}{search_form}{notice}
<div class="card"><table>
<thead><tr><th>Target</th><th>Category</th><th>Status</th><th>Filed</th><th>Action</th></tr></thead>
<tbody>{rows}</tbody></table></div>{pager}"#,
        status_tabs(
            "/admin/reports",
            &["open", "escalated", "resolved", "dismissed", "all"],
            &status,
            &search,
        ),
        pager = pager("/admin/reports", &status, &search, page, has_next),
    );
    Ok(html::page("Reports", &admin, &body).into_response())
}

/// One report with its evidence metadata.
pub async fn report_detail(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
) -> Result<Response, AdminError> {
    let Some(api) = &state.moderation else {
        return Err(AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Trust & safety API is not configured.".into(),
        ));
    };
    let report = api.get_report(id).await?;
    let (evidence, notice) = match api.report_evidence(id).await {
        Ok(evidence) => (evidence, String::new()),
        Err(err) => (
            Vec::new(),
            format!(
                r#"<div class="notice error">Could not load evidence: {}</div>"#,
                escape(&err.to_string())
            ),
        ),
    };
    let evidence_rows = if evidence.is_empty() {
        r#"<tr><td colspan="5" class="muted">No evidence submitted.</td></tr>"#.to_string()
    } else {
        evidence
            .iter()
            .map(|e| {
                format!(
                    r#"<tr>
<td><a href="/admin/evidence/{id}">View</a><div class="muted">{id}</div></td>
<td>{mime}<div class="muted">{size} bytes</div></td>
<td class="muted" style="word-break:break-all">{sha}</td>
<td class="muted">{submitted_by}</td>
<td class="muted">{created}</td>
</tr>"#,
                    id = e.id,
                    mime = escape(&e.mime),
                    size = e.size_bytes,
                    sha = escape(&e.sha256),
                    submitted_by = e.submitted_by,
                    created = e.created_at.format("%Y-%m-%d %H:%M UTC"),
                )
            })
            .collect::<String>()
    };
    let body = format!(
        r#"<p><a href="/admin/reports">← Back to reports</a></p>
<h1>Report</h1>
<div class="card">
<p><strong>{category}</strong> {status} {severity}</p>
<p class="muted">Report {id} · filed {created} by {reporter} against
<a href="/admin/users/{target}">{target}</a></p>
<p>{details}</p>
<p class="muted">Resolution: {resolution}</p>
</div>
<h2>Evidence</h2>{notice}
<div class="card"><table>
<thead><tr><th>Evidence</th><th>Type</th><th>SHA-256</th><th>Submitted by</th><th>Received</th></tr></thead>
<tbody>{evidence_rows}</tbody></table></div>
<p class="muted">Opening evidence is recorded in the chain of custody and the admin audit log.</p>"#,
        category = escape(&report.category.replace('_', " ")),
        status = badge(&report.status),
        severity = badge(&report.severity),
        id = report.id,
        created = report.created_at.format("%Y-%m-%d %H:%M UTC"),
        reporter = report.reporter_id,
        target = report.target_user_id,
        details = escape(report.details.as_deref().unwrap_or("")),
        resolution = escape(report.resolution.as_deref().unwrap_or("")),
    );
    Ok(html::page("Report", &admin, &body).into_response())
}

/// Evidence bytes, served only to an authenticated admin and written to the
/// chain of custody (trust-safety) and the admin audit log.
pub async fn evidence(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
) -> Result<Response, AdminError> {
    let Some(api) = &state.moderation else {
        return Err(AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Trust & safety API is not configured.".into(),
        ));
    };
    let content = api.evidence_content(id, admin.admin_id).await?;
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "admin.evidence.viewed",
        Some(id.to_string()),
        json!({ "mime": content.mime.clone(), "sha256": content.sha256.clone() }),
    )
    .await?;

    let mut response = Response::new(Body::from(content.bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&content.mime)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("inline; filename=\"evidence-{id}\""))
            .expect("generated header is valid"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static("sandbox"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[derive(Deserialize)]
pub struct ResolveReportForm {
    pub csrf: String,
    pub user_id: Uuid,
    pub resolution: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub restriction_action: Option<String>,
    #[serde(default)]
    pub restriction_reason: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

pub async fn resolve_report(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
    ApiForm(form): ApiForm<ResolveReportForm>,
) -> Result<Response, AdminError> {
    check_csrf(&admin, &form.csrf)?;
    require_moderate(&admin)?;
    let api = state.moderation.as_ref().ok_or_else(|| {
        AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Trust & safety API is not configured.".into(),
        )
    })?;

    let restriction = match form
        .restriction_action
        .as_deref()
        .map(str::trim)
        .filter(|action| !action.is_empty())
    {
        Some(action) => {
            let reason = validation::validate_text(
                form.restriction_reason.as_deref().unwrap_or(""),
                TextPurpose::AdminNote,
                FieldLimits::required(1, 1000),
            )
            .map_err(|issue| AdminError::Page(StatusCode::BAD_REQUEST, issue.to_string()))?;
            Some(RestrictionRequest {
                user_id: form.user_id,
                action: action.to_string(),
                reason: reason.value,
                expires_at: parse_expiry(form.expires_at)?,
            })
        }
        None => None,
    };

    let request = ResolveReportAdminRequest {
        resolver_id: admin.admin_id,
        resolution: form.resolution.clone(),
        notes: form
            .notes
            .as_deref()
            .map(|notes| {
                validation::validate_text(
                    notes,
                    TextPurpose::AdminNote,
                    FieldLimits::optional(2000),
                )
                .map(|validated| validated.value)
            })
            .transpose()
            .map_err(|issue| AdminError::Page(StatusCode::BAD_REQUEST, issue.to_string()))?
            .filter(|notes| !notes.is_empty()),
        restriction,
    };
    api.resolve_report(id, &request).await?;
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "report.resolve",
        Some(id.to_string()),
        json!({ "resolution": form.resolution }),
    )
    .await?;
    Ok(Redirect::to("/admin/reports").into_response())
}

// ---------------------------------------------------------------------------
// Appeals
// ---------------------------------------------------------------------------

fn appeal_row(admin: &AdminUser, appeal: &AppealView) -> String {
    let form = if admin.role.can_moderate() && appeal.status == "open" {
        format!(
            r#"<form method="post" action="/admin/appeals/{id}/resolve">
<input type="hidden" name="csrf" value="{csrf}">
<div class="row">
<button type="submit" name="status" value="accepted">Accept</button>
<button type="submit" name="status" value="rejected" class="danger">Reject</button>
</div></form>"#,
            id = appeal.id,
            csrf = escape(&admin.csrf),
        )
    } else {
        String::new()
    };
    format!(
        r#"<tr>
<td><a href="/admin/users/{user}">{user}</a><div class="muted">restriction {restriction}</div></td>
<td>{explanation}</td>
<td>{status}</td>
<td class="muted">{created}</td>
<td>{form}</td>
</tr>"#,
        user = appeal.user_id,
        restriction = appeal.restriction_id,
        explanation = escape(&appeal.explanation),
        status = badge(&appeal.status),
        created = appeal.created_at.format("%Y-%m-%d %H:%M UTC"),
    )
}

pub async fn appeals(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Query(filter): Query<StatusFilter>,
) -> Result<Response, AdminError> {
    let status = filter.status.unwrap_or_else(|| "open".into());
    let status = if ["open", "accepted", "rejected", "all"].contains(&status.as_str()) {
        status
    } else {
        "open".into()
    };
    let mut notice = String::new();
    let mut rows = String::new();
    match &state.moderation {
        Some(api) => match api.list_appeals(&status).await {
            Ok(appeals) => {
                for appeal in &appeals {
                    rows.push_str(&appeal_row(&admin, appeal));
                }
                if appeals.is_empty() {
                    notice = r#"<div class="notice">No appeals match this filter.</div>"#.into();
                }
            }
            Err(err) => {
                notice = format!(
                    r#"<div class="notice error">Could not load appeals: {}</div>"#,
                    escape(&err.to_string())
                )
            }
        },
        None => {
            notice = r#"<div class="notice error">TRUST_SAFETY_SERVICE_URL is not configured, so appeals are unavailable.</div>"#.into()
        }
    }
    let body = format!(
        r#"<h1>Appeals</h1>
{}{notice}
<div class="card"><table>
<thead><tr><th>User</th><th>Explanation</th><th>Status</th><th>Filed</th><th>Action</th></tr></thead>
<tbody>{rows}</tbody></table></div>"#,
        status_tabs(
            "/admin/appeals",
            &["open", "accepted", "rejected", "all"],
            &status,
            "",
        ),
    );
    Ok(html::page("Appeals", &admin, &body).into_response())
}

#[derive(Deserialize)]
pub struct ResolveAppealForm {
    pub csrf: String,
    pub status: String,
}

pub async fn resolve_appeal(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
    ApiForm(form): ApiForm<ResolveAppealForm>,
) -> Result<Response, AdminError> {
    check_csrf(&admin, &form.csrf)?;
    require_moderate(&admin)?;
    if !["accepted", "rejected"].contains(&form.status.as_str()) {
        return Err(AdminError::Page(
            StatusCode::BAD_REQUEST,
            "Appeal decisions are accepted or rejected.".into(),
        ));
    }
    let api = state.moderation.as_ref().ok_or_else(|| {
        AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Trust & safety API is not configured.".into(),
        )
    })?;
    api.resolve_appeal(
        id,
        &ResolveAppealAdminRequest {
            resolver_id: admin.admin_id,
            status: form.status.clone(),
        },
    )
    .await?;
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "appeal.resolve",
        Some(id.to_string()),
        json!({ "status": form.status }),
    )
    .await?;
    Ok(Redirect::to("/admin/appeals").into_response())
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

fn restriction_row(restriction: &RestrictionView) -> String {
    let state = if restriction.revoked_at.is_some() {
        "revoked"
    } else if restriction
        .expires_at
        .map(|expires| expires <= Utc::now())
        .unwrap_or(false)
    {
        "expired"
    } else {
        "active"
    };
    format!(
        r#"<tr><td>{action}</td><td>{reason}</td><td>{status}</td>
<td class="muted">{created}</td><td class="muted">{expires}</td></tr>"#,
        action = escape(&restriction.action.replace('_', " ")),
        reason = escape(&restriction.reason),
        status = badge(state),
        created = restriction.created_at.format("%Y-%m-%d %H:%M"),
        expires = restriction
            .expires_at
            .map(|e| e.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "never".into()),
    )
}

pub async fn user_detail(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
) -> Result<Response, AdminError> {
    let mut restrictions_notice = String::new();
    let mut restrictions: Vec<RestrictionView> = Vec::new();
    match &state.moderation {
        Some(api) => match api.user_restrictions(id).await {
            Ok(rows) => restrictions = rows,
            Err(err) => {
                restrictions_notice = format!(
                    r#"<div class="notice error">Could not load restrictions: {}</div>"#,
                    escape(&err.to_string())
                )
            }
        },
        None => {
            restrictions_notice =
                r#"<div class="notice error">TRUST_SAFETY_SERVICE_URL is not configured.</div>"#
                    .into()
        }
    }

    let (status_html, status) = match &state.identity {
        Some(identity) => match identity.account_status(id).await {
            Ok(AccountStatus {
                status,
                adult_verified,
            }) => (
                format!(
                    r#"{} <span class="muted">adult verified: {}</span>"#,
                    badge(&status),
                    adult_verified
                ),
                Some(status),
            ),
            Err(err) => (
                format!(
                    r#"<div class="notice error">Could not load account status: {}</div>"#,
                    escape(&err.to_string())
                ),
                None,
            ),
        },
        None => (
            r#"<div class="notice">IDENTITY_SERVICE_URL is not configured.</div>"#.into(),
            None,
        ),
    };

    let restriction_rows: String = restrictions.iter().map(restriction_row).collect();
    let can_moderate = admin.role.can_moderate();
    let mut restriction_form = String::new();
    let mut status_form = String::new();
    if can_moderate {
        restriction_form = format!(
            r#"<form method="post" action="/admin/users/{id}/restrictions">
<input type="hidden" name="csrf" value="{csrf}">
<div class="row">
<div><label>Action</label><select name="action">
<option value="warn">Warn</option>
<option value="restrict_matching">Restrict matching</option>
<option value="restrict_messaging">Restrict messaging</option>
<option value="suspend">Suspend</option>
<option value="ban">Ban</option>
</select></div>
<div><label>Reason</label><input name="reason" required></div>
<div><label>Expires (UTC)</label><input name="expires_at" type="datetime-local"></div>
</div>
<button type="submit">Apply restriction</button>
</form>"#,
            id = id,
            csrf = escape(&admin.csrf),
        );
        status_form = format!(
            r#"<form method="post" action="/admin/users/{id}/status">
<input type="hidden" name="csrf" value="{csrf}">
<div class="row">
<div><label>Account status</label><select name="status">
<option value="active">Active</option>
<option value="restricted">Restricted</option>
<option value="suspended">Suspended</option>
<option value="banned">Banned</option>
</select></div>
<div><label>Reason</label><input name="reason"></div>
</div>
<button type="submit" class="danger">Update account status</button>
</form>"#,
            id = id,
            csrf = escape(&admin.csrf),
        );
    }

    let body = format!(
        r#"<h1>User</h1>
<div class="card"><p><strong>{id}</strong></p>
<p>Account status: {status_html}</p>
<p class="muted">Current status value: {current}</p></div>
<h2>Restrictions</h2>
{restrictions_notice}
<div class="card"><table>
<thead><tr><th>Action</th><th>Reason</th><th>State</th><th>Created</th><th>Expires (UTC)</th></tr></thead>
<tbody>{restriction_rows}</tbody></table></div>
<h2>Apply a restriction</h2><div class="card">{restriction_form}</div>
<h2>Change account status</h2><div class="card">{status_form}</div>"#,
        id = id,
        current = escape(status.as_deref().unwrap_or("unknown")),
    );
    Ok(html::page("User", &admin, &body).into_response())
}

#[derive(Deserialize)]
pub struct RestrictionForm {
    pub csrf: String,
    pub action: String,
    pub reason: String,
    #[serde(default)]
    pub expires_at: Option<String>,
}

fn action_to_status(action: &str) -> Option<&'static str> {
    match action {
        "suspend" => Some("suspended"),
        "ban" => Some("banned"),
        "restrict_matching" | "restrict_messaging" => Some("restricted"),
        _ => None,
    }
}

pub async fn create_restriction(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
    ApiForm(form): ApiForm<RestrictionForm>,
) -> Result<Response, AdminError> {
    check_csrf(&admin, &form.csrf)?;
    require_moderate(&admin)?;
    let api = state.moderation.as_ref().ok_or_else(|| {
        AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Trust & safety API is not configured.".into(),
        )
    })?;
    if form.reason.trim().is_empty() {
        return Err(AdminError::Page(
            StatusCode::BAD_REQUEST,
            "A restriction reason is required.".into(),
        ));
    }
    let reason = validation::validate_text(
        &form.reason,
        TextPurpose::AdminNote,
        FieldLimits::required(1, 1000),
    )
    .map_err(|issue| AdminError::Page(StatusCode::BAD_REQUEST, issue.to_string()))?
    .value;
    let restriction = api
        .create_restriction(&CreateRestrictionAdminRequest {
            created_by: admin.admin_id,
            user_id: id,
            action: form.action.clone(),
            reason,
            expires_at: parse_expiry(form.expires_at)?,
        })
        .await?;
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "restriction.create",
        Some(format!("user:{id}")),
        json!({ "restriction_id": restriction.id, "action": form.action }),
    )
    .await?;

    // Enforce the matching account status where the action implies one.
    if let (Some(status), Some(identity)) = (action_to_status(&form.action), &state.identity) {
        if let Err(err) = identity
            .set_status(id, status, Some(form.reason.trim()))
            .await
        {
            return Err(AdminError::Page(
                StatusCode::BAD_GATEWAY,
                format!(
                    "The restriction was recorded, but the account status update failed: {err}"
                ),
            ));
        }
        audit(
            &state.pool,
            admin.admin_id,
            &admin.email,
            "account.status",
            Some(format!("user:{id}")),
            json!({ "status": status }),
        )
        .await?;
    }
    Ok(Redirect::to(&format!("/admin/users/{id}")).into_response())
}

#[derive(Deserialize)]
pub struct SetStatusForm {
    pub csrf: String,
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub async fn set_account_status(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
    Path(id): Path<Uuid>,
    ApiForm(form): ApiForm<SetStatusForm>,
) -> Result<Response, AdminError> {
    check_csrf(&admin, &form.csrf)?;
    require_moderate(&admin)?;
    if !["active", "restricted", "suspended", "banned"].contains(&form.status.as_str()) {
        return Err(AdminError::Page(
            StatusCode::BAD_REQUEST,
            "Unknown account status.".into(),
        ));
    }
    let reason = form
        .reason
        .as_deref()
        .map(|reason| {
            validation::validate_text(reason, TextPurpose::AdminNote, FieldLimits::optional(500))
                .map(|validated| validated.value)
        })
        .transpose()
        .map_err(|issue| AdminError::Page(StatusCode::BAD_REQUEST, issue.to_string()))?;
    let identity = state.identity.as_ref().ok_or_else(|| {
        AdminError::Page(
            StatusCode::SERVICE_UNAVAILABLE,
            "Identity API is not configured.".into(),
        )
    })?;
    identity
        .set_status(id, &form.status, reason.as_deref())
        .await?;
    audit(
        &state.pool,
        admin.admin_id,
        &admin.email,
        "account.status",
        Some(format!("user:{id}")),
        json!({ "status": form.status, "reason": form.reason }),
    )
    .await?;
    Ok(Redirect::to(&format!("/admin/users/{id}")).into_response())
}

// ---------------------------------------------------------------------------
// Audit log and admin accounts
// ---------------------------------------------------------------------------

pub async fn audit_log(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
) -> Result<Response, AdminError> {
    if !matches!(
        admin.role,
        chummatag_contracts::AdminRole::SuperAdmin
            | chummatag_contracts::AdminRole::TrustSafetyAdmin
            | chummatag_contracts::AdminRole::Auditor
    ) {
        return Err(AdminError::Page(
            StatusCode::FORBIDDEN,
            "Your role cannot view the audit log.".into(),
        ));
    }
    let rows: Vec<AuditLogRow> = sqlx::query_as(
        "SELECT actor_email, action, target, details, created_at
             FROM platform.audit_logs ORDER BY created_at DESC LIMIT 100",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut table = String::new();
    for (actor, action, target, details, created) in rows {
        table.push_str(&format!(
            r#"<tr><td class="muted">{created}</td><td>{actor}</td><td>{action}</td>
<td>{target}</td><td><pre>{details}</pre></td></tr>"#,
            created = created.format("%Y-%m-%d %H:%M UTC"),
            actor = escape(&actor),
            action = escape(&action),
            target = escape(target.as_deref().unwrap_or("")),
            details = escape(&details.to_string()),
        ));
    }
    let body = format!(
        r#"<h1>Audit log</h1><div class="card"><table>
<thead><tr><th>When</th><th>Actor</th><th>Action</th><th>Target</th><th>Details</th></tr></thead>
<tbody>{table}</tbody></table></div>"#
    );
    Ok(html::page("Audit", &admin, &body).into_response())
}

pub async fn accounts(
    State(state): State<AppState>,
    Extension(admin): Extension<AdminUser>,
) -> Result<Response, AdminError> {
    if admin.role != chummatag_contracts::AdminRole::SuperAdmin {
        return Err(AdminError::Page(
            StatusCode::FORBIDDEN,
            "Only super admins can manage admin accounts.".into(),
        ));
    }
    let rows: Vec<AdminAccountRow> = sqlx::query_as(
        "SELECT email, display_name, role, status, last_login_at
         FROM platform.admin_accounts ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut table = String::new();
    for (email, name, role, status, last_login) in rows {
        table.push_str(&format!(
            r#"<tr><td>{email}</td><td>{name}</td><td>{role}</td><td>{status}</td>
<td class="muted">{last}</td></tr>"#,
            email = escape(&email),
            name = escape(&name),
            role = badge(&role),
            status = badge(&status),
            last = last_login
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "never".into()),
        ));
    }
    let body = format!(
        r#"<h1>Admin accounts</h1>
<div class="notice">Account management is intentionally read-only in this console; provision
accounts through the deployment tooling.</div>
<div class="card"><table>
<thead><tr><th>Email</th><th>Name</th><th>Role</th><th>Status</th><th>Last login</th></tr></thead>
<tbody>{table}</tbody></table></div>"#
    );
    Ok(html::page("Accounts", &admin, &body).into_response())
}
