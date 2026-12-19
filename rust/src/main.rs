//! RealWorld backend in Rust: a route-for-route port of the Django Ninja reference
//! implementation (github.com/c4ffein/realworld-django-ninja). It reads and writes the same
//! Postgres tables and accepts the same tokens, so the two can run side by side.

mod api;
mod auth;
mod pyjson;
mod validate;

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;

pub struct App {
    pub db: sqlx::PgPool,
    pub secret: Vec<u8>,
}
pub type Shared = Arc<App>;

#[tokio::main]
async fn main() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set (postgresql://user:pass@host/db)");
    // Same signing key as the original, so tokens are valid in both apps during a move.
    let secret = std::env::var("JWT_SECRET_KEY").expect("JWT_SECRET_KEY must be set (Django's SECRET_KEY)").into_bytes();
    let pool_size = std::env::var("DB_POOL").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let db = PgPoolOptions::new().max_connections(pool_size).connect(&url).await.expect("cannot connect to Postgres");
    let app = Arc::new(App { db, secret });
    let router = Router::new().fallback(handle).with_state(app);
    let addr = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8602".into());
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("cannot bind");
    eprintln!("realworld-rust listening on {addr}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("server error");
}

const NOT_FOUND_HTML: &str = "\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>Not Found</title>\n</head>\n<body>\n  <h1>Not Found</h1><p>The requested resource was not found on this server.</p>\n</body>\n</html>\n";
pub const SERVER_ERROR_HTML: &str = "\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>Server Error (500)</title>\n</head>\n<body>\n  <h1>Server Error (500)</h1><p></p>\n</body>\n</html>\n";

pub fn html(status: StatusCode, body: &'static str) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "text/html; charset=utf-8")
        .body(Body::from(body))
        .expect("INFALLIBLE: static response")
}

/// One entry point so 404, 405 and the CORS/security headers behave exactly as Django's
/// URL resolver and middleware stack do.
async fn handle(State(app): State<Shared>, req: Request) -> Response {
    let origin = req.headers().contains_key("origin");
    let preflight = req.method() == Method::OPTIONS && origin && req.headers().contains_key("access-control-request-method");
    let mut resp = if preflight {
        let mut r = html(StatusCode::OK, "");
        let h = r.headers_mut();
        h.insert("access-control-allow-headers", HeaderValue::from_static("accept, authorization, content-type, user-agent, x-csrftoken, x-requested-with"));
        h.insert("access-control-allow-methods", HeaderValue::from_static("DELETE, GET, OPTIONS, PATCH, POST, PUT"));
        h.insert("access-control-max-age", HeaderValue::from_static("86400"));
        r
    } else {
        route(app, req).await
    };
    let vary = if resp.extensions().get::<api::VaryCookie>().is_some() { "origin, Cookie" } else { "origin" };
    let h = resp.headers_mut();
    h.insert("vary", HeaderValue::from_static(vary));
    if origin {
        h.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    }
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    h.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    resp
}

fn method_not_allowed(allow: &'static str) -> Response {
    let mut r = html(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed");
    r.headers_mut().insert("allow", HeaderValue::from_static(allow));
    r
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Query string as Django's QueryDict: `+` is a space, the last value of a repeated key wins.
pub fn query_param(query: Option<&str>, key: &str) -> Option<String> {
    let mut found = None;
    for pair in query?.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if pct_decode(&k.replace('+', " ")) == key {
            found = Some(pct_decode(&v.replace('+', " ")));
        }
    }
    found
}

pub struct Ctx {
    pub app: Shared,
    pub method: Method,
    pub headers: HeaderMap,
    pub query: Option<String>,
    pub body: axum::body::Bytes,
}

async fn route(app: Shared, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    let query = parts.uri.query().map(str::to_string);
    let Ok(body) = to_bytes(body, 10 * 1024 * 1024).await else {
        return html(StatusCode::BAD_REQUEST, "");
    };
    let m = parts.method.clone();
    let ctx = Ctx { app, method: parts.method, headers: parts.headers, query, body };

    let Some(rest) = path.strip_prefix("/api/") else { return html(StatusCode::NOT_FOUND, NOT_FOUND_HTML) };
    let seg: Vec<String> = rest.split('/').map(pct_decode).collect();
    let s: Vec<&str> = seg.iter().map(String::as_str).collect();
    if s.iter().any(|x| x.is_empty()) {
        return html(StatusCode::NOT_FOUND, NOT_FOUND_HTML);
    }
    use Method as M;
    match (s.as_slice(), &m) {
        (["users"], &M::POST) => api::register(ctx).await,
        (["users"], _) => method_not_allowed("POST"),
        (["users", "login"], &M::POST) => api::login(ctx).await,
        (["users", "login"], _) => method_not_allowed("POST"),
        (["user"], &M::GET) => api::get_user(ctx).await,
        (["user"], &M::PUT) => api::put_user(ctx).await,
        (["user"], _) => method_not_allowed("PUT, GET"),
        (["profiles", u], &M::GET) => api::get_profile(ctx, u).await,
        (["profiles", _], _) => method_not_allowed("GET"),
        (["profiles", u, "follow"], &M::POST) => api::follow(ctx, u, true).await,
        (["profiles", u, "follow"], &M::DELETE) => api::follow(ctx, u, false).await,
        (["profiles", _, "follow"], _) => method_not_allowed("POST, DELETE"),
        (["articles", slug, "favorite"], &M::POST) => api::favorite(ctx, slug, true).await,
        (["articles", slug, "favorite"], &M::DELETE) => api::favorite(ctx, slug, false).await,
        (["articles", _, "favorite"], _) => method_not_allowed("POST, DELETE"),
        (["articles", "feed"], &M::GET) => api::feed(ctx).await,
        (["articles", "feed"], _) => method_not_allowed("GET"),
        (["articles"], &M::GET) => api::list_articles(ctx).await,
        (["articles"], &M::POST) => api::create_article(ctx).await,
        (["articles"], _) => method_not_allowed("POST, GET"),
        (["articles", slug], &M::GET) => api::get_article(ctx, slug).await,
        (["articles", slug], &M::PUT) => api::update_article(ctx, slug).await,
        (["articles", slug], &M::DELETE) => api::delete_article(ctx, slug).await,
        (["articles", _], _) => method_not_allowed("DELETE, PUT, GET"),
        (["articles", slug, "comments"], &M::GET) => api::list_comments(ctx, slug).await,
        (["articles", slug, "comments"], &M::POST) => api::create_comment(ctx, slug).await,
        (["articles", _, "comments"], _) => method_not_allowed("POST, GET"),
        (["articles", slug, "comments", id], &M::DELETE) => api::delete_comment(ctx, slug, id).await,
        (["articles", _, "comments", _], _) => method_not_allowed("DELETE"),
        (["tags"], &M::GET) => api::tags(ctx).await,
        (["tags"], _) => method_not_allowed("GET"),
        _ => html(StatusCode::NOT_FOUND, NOT_FOUND_HTML),
    }
}
