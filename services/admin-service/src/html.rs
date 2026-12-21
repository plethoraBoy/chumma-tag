//! Server-rendered HTML for the admin console. Dynamic text is escaped and
//! presentation remains independent from the authentication and moderation APIs.

use crate::session::AdminUser;
use axum::http::StatusCode;
use axum::response::Html;
use chummatag_contracts::AdminRole;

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
:root{color-scheme:dark;--bg:#0b0e15;--rail:#0e121b;--surface:#151b27;--input:#101621;--line:#273143;--ink:#f2f4fa;--muted:#a3aec1;--subtle:#7d8aa1;--accent:#91a7ff;--good:#73dfad;--warn:#ffd17a;--danger:#ff9a9a}
*{box-sizing:border-box}html{min-height:100%;scroll-behavior:smooth}
body{margin:0;min-height:100vh;background:var(--bg);color:var(--ink);font:14px/1.55 Inter,ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif;-webkit-font-smoothing:antialiased}
a{color:var(--accent);text-decoration:none}a:hover{color:#c2ceff}button,input,select,textarea{font:inherit}button{cursor:pointer}
:focus-visible{outline:2px solid var(--accent);outline-offset:3px}
.skip-link{position:fixed;z-index:30;left:16px;top:12px;transform:translateY(-160%);padding:10px 14px;border-radius:9px;background:var(--ink);color:var(--bg)}.skip-link:focus{transform:translateY(0)}
.sidebar{position:fixed;z-index:10;inset:0 auto 0 0;width:252px;display:flex;flex-direction:column;padding:28px 18px 18px;background:var(--rail);border-right:1px solid var(--line)}
.brand-lockup,.login-brand{display:flex;align-items:center;gap:12px;color:var(--ink)}.brand-lockup{padding:2px 8px 30px}
.brand-mark{display:grid;place-items:center;width:42px;height:42px;flex:0 0 42px;border-radius:13px;background:#dce4ff;color:#17234b;font-size:14px;font-weight:850;letter-spacing:-1px}
.brand-copy,.login-brand-copy{display:flex;flex-direction:column;gap:2px}.brand-copy strong{font-size:15px;font-weight:760;letter-spacing:-.35px}
.brand-copy small,.login-brand-copy small{color:var(--subtle);font-size:9px;font-weight:750;letter-spacing:1.5px}
.nav-caption{padding:0 11px 10px;color:#68758b;font-size:9px;font-weight:800;letter-spacing:1.6px}
.sidebar nav{display:flex;flex-direction:column;gap:5px}.nav-link{min-height:44px;display:flex;align-items:center;gap:12px;padding:0 11px;border:1px solid transparent;border-radius:11px;color:#aab4c6;font-size:13px;font-weight:560;transition:background .16s ease,color .16s ease}
.nav-link:hover{color:var(--ink);background:#171f2c;border-color:#222d3e}.nav-link.active{color:#edf0ff;background:#202b45;border-color:#354666}
.nav-index{display:grid;place-items:center;width:24px;height:24px;flex:0 0 24px;border-radius:7px;background:#192233;color:#8d9bb4;font-size:9px;font-weight:800}
.nav-link.active .nav-index{background:#394b73;color:white}
.sidebar-footer{margin-top:auto;padding:16px 4px 0;border-top:1px solid var(--line)}.user-chip{display:flex;align-items:center;gap:10px;min-width:0}
.user-mark{width:34px;height:34px;flex:0 0 34px;display:grid;place-items:center;border-radius:50%;background:#27334d;color:#dce4ff;font-size:12px;font-weight:750}
.user-details{display:flex;min-width:0;flex-direction:column;gap:1px}.user-details strong{overflow:hidden;color:#e8ecf5;font-size:12px;font-weight:650;text-overflow:ellipsis;white-space:nowrap}.user-details small{color:var(--subtle);font-size:10px}
.logout-form{margin-top:12px}.signout-button{width:100%;min-height:38px;margin:0;padding:8px 11px;text-align:left;border:1px solid var(--line);border-radius:9px;background:transparent;color:#aab4c6;font-size:12px;font-weight:600}.signout-button:hover{background:#1a202d;color:var(--ink)}.logout-form input[type=hidden]{display:none}
main{min-height:100vh;margin-left:252px;padding:42px clamp(22px,4vw,62px) 72px}.page-shell{width:100%;max-width:1440px;margin:0 auto}
h1{margin:0 0 24px;color:var(--ink);font-size:clamp(26px,3vw,34px);font-weight:760;letter-spacing:-1.2px;line-height:1.12}
h2{margin:30px 0 12px;color:#e3e8f2;font-size:16px;font-weight:680;letter-spacing:-.25px}p{margin:10px 0}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(205px,1fr));gap:14px}
.card{min-width:0;margin-bottom:14px;padding:20px 21px;border:1px solid var(--line);border-radius:16px;background:var(--surface);box-shadow:0 12px 34px rgba(0,0,0,.13)}
.grid .card{min-height:126px;display:flex;flex-direction:column;justify-content:center;gap:8px}
.stat{color:#f4f6fc;font-size:clamp(30px,3vw,38px);font-weight:760;letter-spacing:-1.8px;line-height:1;font-variant-numeric:tabular-nums}
.muted{color:var(--muted);font-size:12px}.grid .muted{color:#9aa7bc;font-size:12px;font-weight:560}
.card:has(table){overflow-x:auto;padding:7px 12px}table{width:100%;min-width:820px;border-collapse:separate;border-spacing:0}
th,td{padding:13px 12px;border-bottom:1px solid #242e3f;text-align:left;vertical-align:top;font-size:12px}
th{color:#7f8da5;font-size:9px;font-weight:800;letter-spacing:1.15px;text-transform:uppercase}td{color:#d8deea}
tbody tr:last-child td{border-bottom:0}tbody tr:hover td{background:rgba(255,255,255,.018)}td .muted{margin-top:3px;font-size:11px}
.badge{display:inline-flex;align-items:center;min-height:23px;padding:3px 9px;border:1px solid #303b4e;border-radius:999px;background:#202939;color:#c8d0df;font-size:10px;font-weight:700;line-height:1.2;white-space:nowrap}
.badge.open,.badge.escalated,.badge.high,.badge.critical{border-color:#5b472b;background:#3b2d19;color:var(--warn)}
.badge.resolved,.badge.accepted,.badge.active{border-color:#28563f;background:#17382b;color:var(--good)}
.badge.dismissed,.badge.rejected{border-color:#4a344d;background:#2d2335;color:#d5b6ea}
.row{display:flex;align-items:flex-end;flex-wrap:wrap;gap:12px}.row>*{flex:1 1 150px}.row>a.badge{flex:0 0 auto}
label{display:block;margin:13px 0 6px;color:#aab5c8;font-size:11px;font-weight:650}
input,select,textarea{width:100%;min-height:42px;padding:10px 12px;border:1px solid #344056;border-radius:9px;background:var(--input);color:var(--ink);font-size:12px;outline:none}
input:focus,select:focus,textarea:focus{border-color:#91a7ff;box-shadow:0 0 0 3px rgba(145,167,255,.12)}
input::placeholder,textarea::placeholder{color:#65738a}textarea{min-height:84px;resize:vertical}
button{min-height:40px;margin-top:12px;padding:9px 15px;border:1px solid transparent;border-radius:9px;background:#cbd6ff;color:#152044;font-size:12px;font-weight:750;transition:transform .15s ease,background .15s ease}
button:hover{background:#e0e7ff}button:active{transform:translateY(1px)}button.secondary{border-color:#37445a;background:#222c3c;color:#e0e6f1}button.danger{background:#8d343d;color:#fff0f0}
.notice{margin:0 0 16px;padding:12px 15px;border:1px solid #34425b;border-radius:11px;background:#182337;color:#d4dced;font-size:12px}
.notice.error{border-color:#65343b;background:#3b2026;color:#ffb9b9}.notice.success{border-color:#28563f;background:#17382b;color:#a4ebc6}
pre{overflow:auto;padding:14px;border:1px solid var(--line);border-radius:10px;background:#0b1019;color:#c4cfe0;font-size:11px}
.login-body{min-height:100vh;background:#0b0e15}.login-layout{min-height:100vh;max-width:1500px;margin:0 auto;padding:0;display:grid;grid-template-columns:minmax(0,1.05fr) minmax(420px,.95fr)}
.login-story{min-height:100vh;display:flex;flex-direction:column;justify-content:space-between;padding:clamp(32px,6vw,84px);border-right:1px solid var(--line);background:#101722}
.login-brand-copy{font-size:14px;font-weight:800;letter-spacing:-.3px}.eyebrow{color:#9aabff;font-size:9px;font-weight:850;letter-spacing:1.8px;text-transform:uppercase}
.story-copy{max-width:590px;padding:55px 0}.story-copy h1{margin:20px 0 18px;font-size:clamp(38px,5vw,64px);line-height:1.02;letter-spacing:-2.8px}
.story-copy h1 span{display:block;color:#aabaff}.story-copy p{max-width:420px;color:#a3afc3;font-size:14px;line-height:1.8}.story-foot{color:#738097;font-size:10px;letter-spacing:.35px}
.login-main{min-height:100vh;display:flex;flex-direction:column;justify-content:center;padding:clamp(28px,6vw,84px)}
.login-form-wrap{width:100%;max-width:430px;margin:0 auto}.login-heading{margin-bottom:28px}
.login-heading h2{margin:11px 0 7px;color:var(--ink);font-size:30px;font-weight:760;letter-spacing:-1.2px}.login-heading p{margin:0;color:var(--muted);font-size:12px}
.login-card{margin:0;padding:25px;border-color:#2b374b;background:#151c28;box-shadow:0 24px 80px rgba(0,0,0,.2)}
.login-card label{margin-top:16px;font-size:11px}.login-card input{min-height:48px;font-size:13px}.login-card button[type=submit]{width:100%;min-height:48px;margin-top:24px}
.login-note{max-width:430px;margin:18px auto 0;color:#7f8ba1;font-size:10px;line-height:1.7}
.error-page{max-width:600px;margin:12vh auto;padding:0 20px}.error-page .card{padding:26px}
@media(max-width:900px){.sidebar{width:218px;padding:22px 13px 14px}main{margin-left:218px;padding:30px 22px 54px}.login-layout{grid-template-columns:minmax(0,.9fr) minmax(390px,1.1fr)}.login-story,.login-main{padding:34px}}
@media(max-width:680px){
 .sidebar{position:relative;inset:auto;width:100%;padding:12px 14px;border-right:0;border-bottom:1px solid var(--line)}
 .brand-lockup{padding:0 2px 12px}.brand-mark{width:36px;height:36px;flex-basis:36px;border-radius:11px}
 .nav-caption{display:none}.sidebar nav{flex-direction:row;overflow-x:auto;gap:5px;padding-bottom:3px}
 .nav-link{min-height:38px;flex:0 0 auto;gap:7px;padding:0 9px;font-size:11px}.nav-index{width:20px;height:20px;flex-basis:20px;font-size:8px}
 .sidebar-footer{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:10px;padding:10px 2px 0}
 .logout-form{margin:0}.signout-button{width:auto;min-height:34px;padding:6px 10px}
 main{min-height:0;margin-left:0;padding:27px 16px 50px}h1{margin-bottom:19px}
 .grid{grid-template-columns:repeat(2,minmax(0,1fr));gap:10px}.grid .card{min-height:108px;padding:16px}.card{padding:16px;border-radius:13px}
 .login-layout{display:block}.login-story{min-height:0;padding:24px 22px 12px;border-right:0;border-bottom:1px solid var(--line)}
 .story-copy{padding:30px 0 18px}.story-copy h1{margin:12px 0 9px;font-size:36px;letter-spacing:-1.6px}.story-copy p{margin:0;font-size:12px}.story-foot{display:none}
 .login-main{min-height:0;padding:30px 20px 42px}.login-heading{margin-bottom:19px}.login-heading h2{font-size:26px}.login-card{padding:19px}
}
@media(max-width:390px){.grid{grid-template-columns:1fr}}
@media(prefers-reduced-motion:reduce){*,*::before,*::after{scroll-behavior:auto!important;transition-duration:.01ms!important;animation-duration:.01ms!important}}
"#;

fn nav_link(title: &str, active_title: &str, href: &str, index: &str, label: &str) -> String {
    let active = title == active_title;
    format!(
        r#"<a class="nav-link{}" href="{}" aria-current="{}"><span class="nav-index" aria-hidden="true">{}</span><span>{}</span></a>"#,
        if active { " active" } else { "" },
        href,
        if active { "page" } else { "false" },
        index,
        label
    )
}

fn nav(admin: &AdminUser, title: &str) -> String {
    let mut links = String::new();
    links.push_str(&nav_link(title, "Dashboard", "/admin", "01", "Dashboard"));
    links.push_str(&nav_link(
        title,
        "Reports",
        "/admin/reports",
        "02",
        "Reports",
    ));
    links.push_str(&nav_link(
        title,
        "Appeals",
        "/admin/appeals",
        "03",
        "Appeals",
    ));
    links.push_str(&nav_link(title, "Audit", "/admin/audit", "04", "Audit log"));
    if admin.role == AdminRole::SuperAdmin {
        links.push_str(&nav_link(
            title,
            "Accounts",
            "/admin/accounts",
            "05",
            "Admin accounts",
        ));
    }
    let initial = admin
        .display_name
        .chars()
        .next()
        .unwrap_or('A')
        .to_uppercase()
        .to_string();
    format!(
        r#"<header class="sidebar">
<a class="brand-lockup" href="/admin" aria-label="ChummaTag Admin home">
 <span class="brand-mark" aria-hidden="true">ct</span>
 <span class="brand-copy"><strong>ChummaTag</strong><small>ADMIN WORKSPACE</small></span>
</a>
<div class="nav-caption">OPERATIONS</div><nav aria-label="Admin navigation">{links}</nav>
<div class="sidebar-footer">
 <div class="user-chip"><span class="user-mark" aria-hidden="true">{initial}</span>
 <span class="user-details"><strong>{name}</strong><small>{role}</small></span></div>
 <form class="logout-form" method="post" action="/admin/logout">
  <input type="hidden" name="csrf" value="{csrf}">
  <button class="signout-button" type="submit">Sign out</button>
 </form>
</div></header>"#,
        links = links,
        initial = escape(&initial),
        name = escape(&admin.display_name),
        role = escape(admin.role.as_str()),
        csrf = escape(&admin.csrf)
    )
}

pub fn page(title: &str, admin: &AdminUser, body: &str) -> Html<String> {
    Html(format!(
        r##"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="theme-color" content="#0b0e15">
<title>{title} · ChummaTag Admin</title><style>{STYLE}</style></head>
<body class="admin-body"><a class="skip-link" href="#main-content">Skip to main content</a>
{nav}<main id="main-content" tabindex="-1"><div class="page-shell">{body}</div></main></body></html>"##,
        nav = nav(admin, title),
        title = escape(title)
    ))
}

pub fn login_page(error: Option<&str>) -> Html<String> {
    let error = error
        .map(|message| {
            format!(
                r#"<div class="notice error" role="alert">{}</div>"#,
                escape(message)
            )
        })
        .unwrap_or_default();
    Html(format!(
        r##"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="theme-color" content="#0b0e15">
<title>Sign in · ChummaTag Admin</title><style>{STYLE}</style></head>
<body class="login-body"><main class="login-layout">
 <section class="login-story" aria-labelledby="login-story-title">
  <a class="login-brand" href="/admin/login"><span class="brand-mark" aria-hidden="true">ct</span>
   <span class="login-brand-copy">ChummaTag<small>SAFETY OPERATIONS</small></span></a>
  <div class="story-copy"><span class="eyebrow">A safer community starts here</span>
   <h1 id="login-story-title">Keep the community <span>safe by design.</span></h1>
   <p>A focused workspace for the people who protect ChummaTag. Review reports, resolve appeals and keep every decision accountable.</p>
  </div>
  <div class="story-foot">CHUMMATAG · TRUST &amp; SAFETY PLATFORM</div>
 </section>
 <section class="login-main" aria-labelledby="login-title"><div class="login-form-wrap">
  <div class="login-heading"><span class="eyebrow">ADMIN ACCESS</span><h2 id="login-title">Welcome back</h2>
   <p>Sign in with your staff credentials and authenticator code.</p></div>
  {error}
  <div class="card login-card"><form method="post" action="/admin/login">
   <label for="email">Work email</label><input id="email" name="email" type="email" autocomplete="username" placeholder="you@chummatag.com" required>
   <label for="password">Password</label><input id="password" name="password" type="password" autocomplete="current-password" placeholder="Enter your password" required>
   <label for="mfa_code">Authenticator code</label><input id="mfa_code" name="mfa_code" inputmode="numeric" pattern="[0-9]{{6}}" autocomplete="one-time-code" maxlength="6" placeholder="6-digit code" required>
   <button type="submit">Sign in securely</button>
  </form></div>
  <p class="login-note">Access is restricted to authorized ChummaTag staff. Every action is audited. Never share your password or one-time code.</p>
 </div></section>
</main></body></html>"##
    ))
}

pub fn error_page(status: StatusCode, message: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{code} · ChummaTag Admin</title><style>{STYLE}</style></head>
<body class="admin-body"><main class="error-page"><div class="card">
<h1>{code}</h1><div class="notice error" role="alert">{message}</div>
<p><a href="/admin">Back to the dashboard</a></p></div></main></body></html>"#,
        code = status.as_u16(),
        message = escape(message)
    ))
}

pub fn badge(status: &str) -> String {
    let class = if status
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        status
    } else {
        "neutral"
    };
    format!(
        r#"<span class="badge {class}">{text}</span>"#,
        class = escape(class),
        text = escape(&status.replace('_', " "))
    )
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes_html_metacharacters() {
        assert_eq!(
            escape("<script>alert('x' & \"y\")</script>"),
            "&lt;script&gt;alert(&#39;x&#39; &amp; &quot;y&quot;)&lt;/script&gt;"
        );
    }

    #[test]
    fn preserves_unicode_text_when_escaping() {
        assert_eq!(escape("ChummaTag — பாதுகாப்பு"), "ChummaTag — பாதுகாப்பு");
    }
}
