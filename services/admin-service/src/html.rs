//! Server-rendered HTML for the admin console. Everything is escaped; there
//! are no client-side frameworks or external assets.

use axum::http::StatusCode;
use axum::response::Html;

use chummatag_contracts::AdminRole;

use crate::session::AdminUser;

pub fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

const STYLE: &str = r#"
:root { color-scheme: dark; }
* { box-sizing: border-box; }
body { margin: 0; background: #0e1014; color: #e7e9ee;
  font: 15px/1.5 -apple-system, "Segoe UI", Roboto, sans-serif; }
a { color: #8ab4ff; text-decoration: none; }
a:hover { text-decoration: underline; }
header { display: flex; align-items: center; gap: 18px; padding: 14px 22px;
  background: #141821; border-bottom: 1px solid #232a38; }
header .brand { font-weight: 700; letter-spacing: .4px; color: #fff; }
header nav { display: flex; gap: 14px; flex-wrap: wrap; }
header nav a { color: #aab3c5; padding: 4px 8px; border-radius: 6px; }
header nav a:hover { background: #1d2431; color: #fff; text-decoration: none; }
header .who { margin-left: auto; color: #8b94a7; font-size: 13px; }
main { max-width: 1080px; margin: 0 auto; padding: 24px 22px 80px; }
h1 { font-size: 22px; margin: 0 0 18px; }
h2 { font-size: 16px; margin: 26px 0 10px; color: #c6cddb; }
.card { background: #141821; border: 1px solid #232a38; border-radius: 12px;
  padding: 16px 18px; margin-bottom: 14px; }
.grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 14px; }
.stat { font-size: 30px; font-weight: 700; color: #fff; }
.muted { color: #8b94a7; font-size: 13px; }
table { width: 100%; border-collapse: collapse; }
th, td { text-align: left; padding: 9px 10px; border-bottom: 1px solid #202736;
  vertical-align: top; font-size: 14px; }
th { color: #8b94a7; font-weight: 600; font-size: 12px; text-transform: uppercase;
  letter-spacing: .5px; }
tr:last-child td { border-bottom: none; }
.badge { display: inline-block; padding: 2px 8px; border-radius: 99px;
  font-size: 12px; background: #232a38; color: #c6cddb; }
.badge.open, .badge.escalated { background: #3a2a12; color: #ffce7a; }
.badge.resolved, .badge.accepted { background: #14311f; color: #7ee2a8; }
.badge.dismissed, .badge.rejected { background: #2a2330; color: #c6a8e2; }
.badge.active { background: #14311f; color: #7ee2a8; }
label { display: block; margin: 10px 0 4px; color: #aab3c5; font-size: 13px; }
input, select, textarea { width: 100%; padding: 9px 10px; border-radius: 8px;
  border: 1px solid #2b3345; background: #0e1014; color: #e7e9ee; font: inherit; }
textarea { min-height: 68px; }
button { margin-top: 12px; padding: 9px 14px; border-radius: 8px; border: 0;
  background: #3b6cf6; color: #fff; font-weight: 600; cursor: pointer; font: inherit; }
button.secondary { background: #2b3345; }
button.danger { background: #b3261e; }
.row { display: flex; gap: 10px; flex-wrap: wrap; align-items: flex-end; }
.row > * { flex: 1 1 150px; }
.notice { padding: 10px 14px; border-radius: 8px; background: #1a2130; color: #c6cddb;
  border: 1px solid #2b3345; margin-bottom: 14px; }
.notice.error { background: #2a1414; border-color: #5b2626; color: #ffb4ae; }
.notice.success { background: #12261a; border-color: #265738; color: #9fe6b8; }
.login { max-width: 380px; margin: 9vh auto; }
pre { background: #0a0c10; padding: 12px; border-radius: 8px; overflow: auto;
  font-size: 12.5px; color: #b9c2d4; }
"#;

fn nav(admin: &AdminUser) -> String {
    let mut links = String::from(
        r#"<a href="/admin">Dashboard</a><a href="/admin/reports">Reports</a>
<a href="/admin/appeals">Appeals</a><a href="/admin/audit">Audit</a>"#,
    );
    if admin.role == AdminRole::SuperAdmin {
        links.push_str(r#"<a href="/admin/accounts">Accounts</a>"#);
    }
    format!(
        r#"<header><span class="brand">ChummaTag Admin</span><nav>{links}</nav>
<span class="who">{} · {} · <form method="post" action="/admin/logout" style="display:inline">
<input type="hidden" name="csrf" value="{}">
<button class="secondary" style="margin:0;padding:4px 10px">Sign out</button></form></span></header>"#,
        escape(&admin.display_name),
        escape(admin.role.as_str()),
        escape(&admin.csrf)
    )
}

pub fn page(title: &str, admin: &AdminUser, body: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · ChummaTag Admin</title><style>{STYLE}</style></head>
<body>{}<main>{body}</main></body></html>"#,
        nav(admin),
        title = escape(title)
    ))
}

pub fn login_page(error: Option<&str>) -> Html<String> {
    let error = error
        .map(|message| format!(r#"<div class="notice error">{}</div>"#, escape(message)))
        .unwrap_or_default();
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in · ChummaTag Admin</title><style>{STYLE}</style></head>
<body><main class="login">
<h1>ChummaTag Admin</h1>
{error}
<div class="card">
<form method="post" action="/admin/login">
<label for="email">Email</label>
<input id="email" name="email" type="email" autocomplete="username" required>
<label for="password">Password</label>
<input id="password" name="password" type="password" autocomplete="current-password" required>
<label for="mfa_code">Authenticator code</label>
<input id="mfa_code" name="mfa_code" inputmode="numeric" pattern="[0-9]{{6}}"
  autocomplete="one-time-code" maxlength="6" required>
<button type="submit">Sign in</button>
</form></div>
<p class="muted">Access is restricted to authorized ChummaTag staff. Every action is audited.</p>
</main></body></html>"#
    ))
}

pub fn error_page(status: StatusCode, message: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>{code} · ChummaTag Admin</title><style>{STYLE}</style></head>
<body><main><h1>{code}</h1><div class="notice error">{message}</div>
<p><a href="/admin">Back to the dashboard</a></p></main></body></html>"#,
        code = status.as_u16(),
        message = escape(message)
    ))
}

pub fn badge(status: &str) -> String {
    format!(
        r#"<span class="badge {class}">{text}</span>"#,
        class = escape(status),
        text = escape(&status.replace('_', " "))
    )
}
