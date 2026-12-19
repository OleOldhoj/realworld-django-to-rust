//! The 19 RealWorld endpoints, each answering what the Django Ninja original answers:
//! same status codes, same JSON (key order included), same validation messages.
//! Four requests that crash the original with a 500 get a proper answer here instead;
//! each is marked `INTENTIONAL DIFFERENCE` and listed in the replay report.

use crate::auth::{self, Auth, User};
use crate::validate::{self as v, Errors, OptStr};
use crate::{html, pyjson, query_param, Ctx, SERVER_ERROR_HTML};
use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{DateTime, Utc};
use rand::Rng;
use serde_json::{json, Map, Value};
use sqlx::PgPool;

type R = Result<Response, Response>;

// ---------- responses ----------

fn json_resp(status: StatusCode, body: &Value) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "application/json; charset=utf-8")
        .body(Body::from(pyjson::dumps(body)))
        .expect("INFALLIBLE: valid response")
}

fn error(status: StatusCode, field: &str, msg: &str) -> Response {
    json_resp(status, &json!({"errors": {field: [msg]}}))
}

fn invalid(errs: &Errors) -> Response {
    json_resp(StatusCode::UNPROCESSABLE_ENTITY, &errs.to_value())
}

fn no_content() -> Response {
    html(StatusCode::NO_CONTENT, "")
}

/// `return 409, None` in the original: a JSON `null` body.
fn conflict_null() -> Response {
    json_resp(StatusCode::CONFLICT, &Value::Null)
}

fn server_error(e: impl std::fmt::Display) -> Response {
    eprintln!("internal error: {e}");
    html(StatusCode::INTERNAL_SERVER_ERROR, SERVER_ERROR_HTML)
}

trait OrFail<T> {
    fn or_500(self) -> Result<T, Response>;
}
impl<T, E: std::fmt::Display> OrFail<T> for Result<T, E> {
    fn or_500(self) -> Result<T, Response> {
        self.map_err(server_error)
    }
}

fn done(r: R) -> Response {
    r.unwrap_or_else(|e| e)
}

/// Django's JSON encoder: ISO 8601, milliseconds (truncated) when there is a fraction, `Z`.
fn dt(t: &DateTime<Utc>) -> String {
    if t.timestamp_subsec_micros() == 0 {
        t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
    }
}

fn blank_to_null(s: Option<&str>) -> Value {
    match s {
        Some(x) if !x.is_empty() => Value::String(x.to_string()),
        _ => Value::Null,
    }
}

fn profile_json(following: bool, bio: &str, image: Option<&str>, username: &str) -> Value {
    json!({"following": following, "bio": blank_to_null(Some(bio)), "image": blank_to_null(image), "username": username})
}

// ---------- auth and input ----------

async fn require(ctx: &Ctx) -> Result<User, Response> {
    let header = ctx.headers.get("authorization").and_then(|h| h.to_str().ok());
    match auth::authenticate(&ctx.app.db, &ctx.app.secret, header).await.or_500()? {
        Auth::Ok(u) => Ok(u),
        Auth::Missing => Err(error(StatusCode::UNAUTHORIZED, "token", "is missing")),
        // INTENTIONAL DIFFERENCE: the original raises an unhandled APIError here (500).
        Auth::Invalid => Err(error(StatusCode::UNAUTHORIZED, "token", "is invalid")),
    }
}

/// `TokenAuth(pass_even=True)`: a bad or missing token means anonymous.
async fn optional(ctx: &Ctx) -> Result<Option<User>, Response> {
    let header = ctx.headers.get("authorization").and_then(|h| h.to_str().ok());
    Ok(match auth::authenticate(&ctx.app.db, &ctx.app.secret, header).await.or_500()? {
        Auth::Ok(u) => Some(u),
        _ => None,
    })
}

fn body(ctx: &Ctx) -> Result<Value, Response> {
    serde_json::from_slice(&ctx.body).map_err(|_| json_resp(StatusCode::BAD_REQUEST, &json!({"detail": "Cannot parse request body"})))
}

/// `limit` and `offset` as the original reads them, plus a 422 where Django's queryset
/// slicing would raise on a negative index.
fn paging(ctx: &Ctx, errs: &mut Errors) -> (i64, i64) {
    let mut get = |key: &str, default: i64| match query_param(ctx.query.as_deref(), key) {
        None => default,
        Some(raw) => v::parse_int(&raw).unwrap_or_else(|| {
            errs.add(key, v::NOT_INT);
            default
        }),
    };
    let limit = get("limit", 20);
    let offset = get("offset", 0);
    (limit, offset)
}

fn check_slice(limit: i64, offset: i64) -> Result<(), Response> {
    // INTENTIONAL DIFFERENCE: the original crashes (500, "Negative indexing is not supported").
    if offset < 0 {
        return Err(error(StatusCode::UNPROCESSABLE_ENTITY, "offset", "Input should be greater than or equal to 0"));
    }
    if offset.saturating_add(limit) < 0 {
        return Err(error(StatusCode::UNPROCESSABLE_ENTITY, "limit", "Input should be greater than or equal to 0"));
    }
    Ok(())
}

fn unique_field(e: &sqlx::Error) -> Option<&'static str> {
    let db = e.as_database_error()?;
    if db.code().as_deref() != Some("23505") {
        return None;
    }
    let c = db.constraint().unwrap_or("");
    Some(if c.contains("email") {
        "email"
    } else if c.contains("username") {
        "username"
    } else if c.contains("slug") {
        "slug"
    } else {
        "unknown"
    })
}

async fn hash_password(pw: String) -> Result<String, Response> {
    tokio::task::spawn_blocking(move || auth::make_password(&pw)).await.or_500()
}

// ---------- users and profiles ----------

fn user_out_login(u: &User, token: &str) -> Value {
    json!({"user": {"username": u.username, "email": u.email, "bio": blank_to_null(Some(&u.bio)), "image": blank_to_null(u.image.as_deref()), "token": token}})
}

fn user_out_mine(u: &User, token: &str) -> Value {
    json!({"user": {"email": u.email, "bio": blank_to_null(Some(&u.bio)), "image": blank_to_null(u.image.as_deref()), "username": u.username, "token": token}})
}

pub async fn register(ctx: Ctx) -> Response {
    done(async {
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let mut fields = (None, None, None);
        if let Some(inner) = v::unwrap_body(&b, "user", &mut errs) {
            let email = v::req_str(&inner, "email", &mut errs).and_then(|s| {
                if s.is_empty() {
                    errs.add("email", v::BLANK);
                    None
                } else if let Some(n) = v::normalize_email(&s) {
                    Some(n)
                } else {
                    errs.add("email", v::INVALID);
                    None
                }
            });
            let mut non_empty = |f: &str| {
                v::req_str(&inner, f, &mut errs).and_then(|s| {
                    if s.is_empty() {
                        errs.add(f, v::BLANK);
                        None
                    } else {
                        Some(s)
                    }
                })
            };
            let password = non_empty("password");
            let username = non_empty("username");
            fields = (email, password, username);
        }
        let (Some(email), Some(password), Some(username)) = fields else { return Err(invalid(&errs)) };
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        let hash = hash_password(password).await?;
        let row: Result<(i64,), sqlx::Error> = sqlx::query_as(
            "INSERT INTO accounts_user (password, last_login, is_superuser, is_staff, is_active, date_joined, email, username, bio, image)
             VALUES ($1, NULL, false, false, true, now(), $2, $3, '', NULL) RETURNING id",
        )
        .bind(&hash)
        .bind(&email)
        .bind(&username)
        .fetch_one(&ctx.app.db)
        .await;
        let id = match row {
            Ok((id,)) => id,
            Err(e) => match unique_field(&e) {
                Some(f) => return Err(error(StatusCode::CONFLICT, f, "has already been taken")),
                None => return Err(server_error(e)),
            },
        };
        let user = User { id, email, username, bio: String::new(), image: None };
        let token = auth::create_token(&ctx.app.db, &ctx.app.secret, id).await.or_500()?;
        Ok(json_resp(StatusCode::CREATED, &user_out_login(&user, &token)))
    }
    .await)
}

pub async fn login(ctx: Ctx) -> Response {
    done(async {
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let mut creds = (None, None);
        if let Some(inner) = v::unwrap_body(&b, "user", &mut errs) {
            let email = v::req_str(&inner, "email", &mut errs).and_then(|s| {
                if s.is_empty() {
                    errs.add("email", v::BLANK);
                    None
                } else if let Some(n) = v::normalize_email(&s) {
                    Some(n)
                } else {
                    errs.add("email", v::INVALID);
                    None
                }
            });
            let password = v::req_str(&inner, "password", &mut errs).and_then(|s| {
                if s.is_empty() {
                    errs.add("password", v::BLANK);
                    None
                } else {
                    Some(s)
                }
            });
            creds = (email, password);
        }
        let (Some(email), Some(password)) = creds else { return Err(invalid(&errs)) };
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        let row: Option<(i64, String, bool, String, String, Option<String>)> =
            sqlx::query_as("SELECT id, password, is_active, username, bio, image FROM accounts_user WHERE email = $1")
                .bind(&email)
                .fetch_optional(&ctx.app.db)
                .await
                .or_500()?;
        let denied = || error(StatusCode::UNAUTHORIZED, "credentials", "invalid");
        let Some((id, encoded, active, username, bio, image)) = row else {
            // Like Django's ModelBackend: hash anyway so a missing user takes as long as a wrong password.
            hash_password(password).await?;
            return Err(denied());
        };
        let ok = tokio::task::spawn_blocking(move || auth::check_password(&password, &encoded)).await.or_500()?;
        if !ok || !active {
            return Err(denied());
        }
        let user = User { id, email, username, bio, image };
        let token = auth::create_token(&ctx.app.db, &ctx.app.secret, id).await.or_500()?;
        Ok(json_resp(StatusCode::OK, &user_out_login(&user, &token)))
    }
    .await)
}

pub async fn get_user(ctx: Ctx) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let token = auth::create_token(&ctx.app.db, &ctx.app.secret, me.id).await.or_500()?;
        Ok(json_resp(StatusCode::OK, &user_out_mine(&me, &token)))
    }
    .await)
}

pub async fn put_user(ctx: Ctx) -> Response {
    done(async {
        let mut me = require(&ctx).await?;
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let Some(inner) = v::unwrap_body(&b, "user", &mut errs) else { return Err(invalid(&errs)) };
        let email = v::update_str(&inner, "email", &mut errs).ok().flatten().and_then(|s| {
            if s.is_empty() {
                errs.add("email", v::BLANK);
                None
            } else if let Some(n) = v::normalize_email(&s) {
                Some(n)
            } else {
                errs.add("email", v::INVALID);
                None
            }
        });
        let bio = v::update_str(&inner, "bio", &mut errs).ok().flatten();
        let image = v::update_str(&inner, "image", &mut errs).ok().flatten();
        let username = v::update_str(&inner, "username", &mut errs).ok().flatten().and_then(|s| {
            if s.is_empty() {
                errs.add("username", v::BLANK);
                None
            } else {
                Some(s)
            }
        });
        let password = v::update_str(&inner, "password", &mut errs).ok().flatten().and_then(|s| {
            let n = s.chars().count();
            if n == 0 {
                errs.add("password", v::BLANK);
                None
            } else if n < 8 {
                errs.add("password", "must be at least 8 characters long");
                None
            } else {
                Some(s)
            }
        });
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        if let Some(e) = email {
            me.email = e;
        }
        if let Some(b) = bio {
            me.bio = b;
        }
        if let Some(i) = image {
            me.image = Some(i);
        }
        if let Some(u) = username {
            me.username = u;
        }
        let hash = match password {
            Some(p) => Some(hash_password(p).await?),
            None => None,
        };
        let res = sqlx::query(
            "UPDATE accounts_user SET email = $1, bio = $2, image = $3, username = $4, password = COALESCE($5, password) WHERE id = $6",
        )
        .bind(&me.email)
        .bind(&me.bio)
        .bind(&me.image)
        .bind(&me.username)
        .bind(&hash)
        .bind(me.id)
        .execute(&ctx.app.db)
        .await;
        if let Err(e) = res {
            // INTENTIONAL DIFFERENCE: the original lets the IntegrityError through (500).
            return Err(match unique_field(&e) {
                Some(f) => error(StatusCode::CONFLICT, f, "has already been taken"),
                None => server_error(e),
            });
        }
        let token = auth::create_token(&ctx.app.db, &ctx.app.secret, me.id).await.or_500()?;
        Ok(json_resp(StatusCode::OK, &user_out_mine(&me, &token)))
    }
    .await)
}

async fn find_profile(db: &PgPool, username: &str) -> Result<(i64, String, String, Option<String>), Response> {
    let row: Option<(i64, String, String, Option<String>)> =
        sqlx::query_as("SELECT id, username, bio, image FROM accounts_user WHERE username = $1").bind(username).fetch_optional(db).await.or_500()?;
    row.ok_or_else(|| error(StatusCode::NOT_FOUND, "profile", "not found"))
}

/// Does `viewer` follow `author`? (`accounts_user_followers` stores author in `from_user_id`.)
async fn follows(db: &PgPool, author: i64, viewer: i64) -> Result<bool, Response> {
    let (b,): (bool,) = sqlx::query_as("SELECT EXISTS(SELECT 1 FROM accounts_user_followers WHERE from_user_id = $1 AND to_user_id = $2)")
        .bind(author)
        .bind(viewer)
        .fetch_one(db)
        .await
        .or_500()?;
    Ok(b)
}

pub async fn get_profile(ctx: Ctx, username: &str) -> Response {
    done(async {
        let viewer = optional(&ctx).await?;
        let (id, username, bio, image) = find_profile(&ctx.app.db, username).await?;
        let following = match &viewer {
            Some(me) => follows(&ctx.app.db, id, me.id).await?,
            None => false,
        };
        Ok(json_resp(StatusCode::OK, &json!({"profile": profile_json(following, &bio, image.as_deref(), &username)})))
    }
    .await)
}

pub async fn follow(ctx: Ctx, username: &str, add: bool) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let db = &ctx.app.db;
        let (id, username, bio, image) = find_profile(db, username).await?;
        if id == me.id {
            return Err(error(StatusCode::FORBIDDEN, "profile", "forbidden"));
        }
        let already = follows(db, id, me.id).await?;
        if add == already {
            return Err(conflict_null());
        }
        let sql = if add {
            "INSERT INTO accounts_user_followers (from_user_id, to_user_id) VALUES ($1, $2)"
        } else {
            "DELETE FROM accounts_user_followers WHERE from_user_id = $1 AND to_user_id = $2"
        };
        sqlx::query(sql).bind(id).bind(me.id).execute(db).await.or_500()?;
        Ok(json_resp(StatusCode::OK, &json!({"profile": profile_json(add, &bio, image.as_deref(), &username)})))
    }
    .await)
}

// ---------- articles ----------

#[derive(sqlx::FromRow)]
struct ArticleRow {
    id: i64,
    slug: String,
    title: String,
    summary: String,
    content: String,
    created: DateTime<Utc>,
    updated: DateTime<Utc>,
    author_id: i64,
    username: String,
    bio: String,
    image: Option<String>,
    favorites_count: i64,
    favorited: bool,
    following: bool,
    tags: Vec<String>,
}

#[derive(Default)]
struct Filter<'a> {
    id: Option<i64>,
    slug: Option<&'a str>,
    tag: Option<&'a str>,
    author: Option<&'a str>,
    favorited_by: Option<&'a str>,
    feed_of: Option<i64>,
}

/// FROM/WHERE for the article queries, with only the filters in use, so Postgres plans each
/// shape on its own (one catch-all `$n IS NULL OR ...` query gets a poor generic plan).
fn article_where<'q>(qb: &mut sqlx::QueryBuilder<'q, sqlx::Postgres>, f: &Filter<'q>) {
    qb.push(" FROM articles_article a JOIN accounts_user u ON u.id = a.author_id WHERE true");
    if let Some(id) = f.id {
        qb.push(" AND a.id = ").push_bind(id);
    }
    if let Some(slug) = f.slug {
        qb.push(" AND a.slug = ").push_bind(slug);
    }
    if let Some(tag) = f.tag {
        qb.push(" AND a.id IN (SELECT at.article_id FROM articles_article_tags at JOIN articles_tag t ON t.id = at.tag_id WHERE t.name = ")
            .push_bind(tag)
            .push(")");
    }
    if let Some(author) = f.author {
        qb.push(" AND u.username = ").push_bind(author);
    }
    if let Some(fav) = f.favorited_by {
        qb.push(" AND a.id IN (SELECT f.article_id FROM articles_article_favorites f JOIN accounts_user fu ON fu.id = f.user_id WHERE fu.username = ")
            .push_bind(fav)
            .push(")");
    }
    if let Some(me) = f.feed_of {
        qb.push(" AND a.author_id IN (SELECT fl.from_user_id FROM accounts_user_followers fl WHERE fl.to_user_id = ").push_bind(me).push(")");
    }
}

async fn load_articles(db: &PgPool, f: &Filter<'_>, viewer: Option<i64>, limit: i64, offset: i64) -> Result<Vec<ArticleRow>, Response> {
    let mut qb = sqlx::QueryBuilder::new(
        "SELECT a.id, a.slug, a.title, a.summary, a.content, a.created, a.updated, a.author_id, u.username, u.bio, u.image,
           (SELECT count(*) FROM articles_article_favorites f WHERE f.article_id = a.id) AS favorites_count, ",
    );
    match viewer {
        Some(v) => {
            qb.push("EXISTS(SELECT 1 FROM articles_article_favorites f WHERE f.article_id = a.id AND f.user_id = ").push_bind(v);
            qb.push(") AS favorited, EXISTS(SELECT 1 FROM accounts_user_followers fl WHERE fl.from_user_id = a.author_id AND fl.to_user_id = ").push_bind(v);
            qb.push(") AS following, ");
        }
        None => {
            qb.push("false AS favorited, false AS following, ");
        }
    }
    qb.push("COALESCE((SELECT array_agg(t.name) FROM articles_article_tags at JOIN articles_tag t ON t.id = at.tag_id WHERE at.article_id = a.id), '{}') AS tags");
    article_where(&mut qb, f);
    qb.push(" ORDER BY a.created DESC LIMIT ").push_bind(limit).push(" OFFSET ").push_bind(offset);
    let mut rows: Vec<ArticleRow> = qb.build_query_as().fetch_all(db).await.or_500()?;
    for r in &mut rows {
        r.tags.sort(); // Python's sorted(): code point order
    }
    Ok(rows)
}

async fn count_articles(db: &PgPool, f: &Filter<'_>) -> Result<i64, Response> {
    let mut qb = sqlx::QueryBuilder::new("SELECT count(*)");
    article_where(&mut qb, f);
    let (n,): (i64,) = qb.build_query_as().fetch_one(db).await.or_500()?;
    Ok(n)
}

async fn one_article(db: &PgPool, f: Filter<'_>, viewer: Option<i64>) -> Result<ArticleRow, Response> {
    load_articles(db, &f, viewer, 1, 0).await?.into_iter().next().ok_or_else(|| error(StatusCode::NOT_FOUND, "article", "not found"))
}

fn article_json(a: &ArticleRow, with_body: bool) -> Value {
    let mut m = Map::new();
    m.insert("description".into(), Value::String(a.summary.clone()));
    if with_body {
        m.insert("body".into(), Value::String(a.content.clone()));
    }
    m.insert("createdAt".into(), Value::String(dt(&a.created)));
    m.insert("updatedAt".into(), Value::String(dt(&a.updated)));
    m.insert("favorited".into(), Value::Bool(a.favorited));
    m.insert("favoritesCount".into(), json!(a.favorites_count));
    m.insert("author".into(), profile_json(a.following, &a.bio, a.image.as_deref(), &a.username));
    m.insert("tagList".into(), json!(a.tags));
    m.insert("slug".into(), Value::String(a.slug.clone()));
    m.insert("title".into(), Value::String(a.title.clone()));
    Value::Object(m)
}

pub async fn list_articles(ctx: Ctx) -> Response {
    done(async {
        // The original's list route has no auth: `favorited` and `following` are always false.
        let mut errs = Errors::default();
        let q = ctx.query.as_deref();
        let non_empty = |k: &str| query_param(q, k).filter(|s| !s.is_empty());
        let (tag, author, fav) = (non_empty("tag"), non_empty("author"), non_empty("favorited"));
        let (limit, offset) = paging(&ctx, &mut errs);
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        // Past validation the original's view reads `request.user`, which loads the session
        // and makes Django add `Vary: Cookie`, whatever the outcome.
        let vary_cookie = |mut r: Response| {
            r.extensions_mut().insert(VaryCookie);
            r
        };
        check_slice(limit, offset).map_err(vary_cookie)?;
        let f = Filter { tag: tag.as_deref(), author: author.as_deref(), favorited_by: fav.as_deref(), ..Default::default() };
        let rows = load_articles(&ctx.app.db, &f, None, limit.max(0), offset).await?;
        let count = count_articles(&ctx.app.db, &f).await?;
        let list: Vec<Value> = rows.iter().map(|a| article_json(a, false)).collect();
        Ok(vary_cookie(json_resp(StatusCode::OK, &json!({"articles": list, "articlesCount": count}))))
    }
    .await)
}

/// Marks a response whose `Vary` header must also name `Cookie`.
#[derive(Clone, Copy)]
pub struct VaryCookie;

pub async fn feed(ctx: Ctx) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let mut errs = Errors::default();
        let (limit, offset) = paging(&ctx, &mut errs);
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        check_slice(limit, offset)?;
        let f = Filter { feed_of: Some(me.id), ..Default::default() };
        let rows = load_articles(&ctx.app.db, &f, Some(me.id), limit.max(0), offset).await?;
        let count = count_articles(&ctx.app.db, &f).await?;
        let list: Vec<Value> = rows.iter().map(|a| article_json(a, false)).collect();
        Ok(json_resp(StatusCode::OK, &json!({"articlesCount": count, "articles": list})))
    }
    .await)
}

pub async fn get_article(ctx: Ctx, slug: &str) -> Response {
    done(async {
        let viewer = optional(&ctx).await?;
        let a = one_article(&ctx.app.db, Filter { slug: Some(slug), ..Default::default() }, viewer.map(|u| u.id)).await?;
        Ok(json_resp(StatusCode::OK, &json!({"article": article_json(&a, true)})))
    }
    .await)
}

/// `Tag.objects.get_or_create(name=...)` for each name, in order.
async fn get_or_create_tags(db: &PgPool, names: &[String]) -> Result<Vec<i64>, Response> {
    let mut ids = Vec::with_capacity(names.len());
    for name in names {
        let found: Option<(i64,)> = sqlx::query_as("SELECT id FROM articles_tag WHERE name = $1").bind(name).fetch_optional(db).await.or_500()?;
        let id = match found {
            Some((id,)) => id,
            None => {
                let (id,): (i64,) = sqlx::query_as("INSERT INTO articles_tag (name) VALUES ($1) ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id")
                    .bind(name)
                    .fetch_one(db)
                    .await
                    .or_500()?;
                id
            }
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// `Article.save()`: slug from the title, with a random suffix if another article has it.
async fn unique_slug(db: &PgPool, title: &str, exclude: Option<i64>) -> Result<String, Response> {
    let slug = v::slugify(title);
    let (taken,): (bool,) = sqlx::query_as("SELECT EXISTS(SELECT 1 FROM articles_article WHERE slug = $1 AND ($2::bigint IS NULL OR id <> $2))")
        .bind(&slug)
        .bind(exclude)
        .fetch_one(db)
        .await
        .or_500()?;
    if taken {
        let suffix: String = (0..8).map(|_| format!("{:x}", rand::thread_rng().gen_range(0..16u8))).collect();
        Ok(format!("{slug}-{suffix}"))
    } else {
        Ok(slug)
    }
}

pub async fn create_article(ctx: Ctx) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let Some(inner) = v::unwrap_body(&b, "article", &mut errs) else { return Err(invalid(&errs)) };
        let mut non_empty = |f: &str| {
            v::req_str(&inner, f, &mut errs).and_then(|s| {
                if s.is_empty() {
                    errs.add(f, v::BLANK);
                    None
                } else {
                    Some(s)
                }
            })
        };
        let title = non_empty("title");
        let summary = non_empty("description");
        let content = non_empty("body");
        let tags = v::tag_list(&inner, &mut errs);
        let (Some(title), Some(summary), Some(content), Ok(tags)) = (title, summary, content, tags) else { return Err(invalid(&errs)) };
        let db = &ctx.app.db;
        let tag_ids = get_or_create_tags(db, &tags.unwrap_or_default()).await?;
        let slug = unique_slug(db, &title, None).await?;
        let mut tx = db.begin().await.or_500()?;
        let inserted: Result<(i64,), sqlx::Error> = sqlx::query_as(
            "INSERT INTO articles_article (title, summary, content, created, updated, slug, author_id) VALUES ($1, $2, $3, now(), now(), $4, $5) RETURNING id",
        )
        .bind(&title)
        .bind(&summary)
        .bind(&content)
        .bind(&slug)
        .bind(me.id)
        .fetch_one(&mut *tx)
        .await;
        let id = match inserted {
            Ok((id,)) => id,
            Err(e) => match unique_field(&e) {
                Some(f) => return Err(error(StatusCode::CONFLICT, if f == "slug" { "title" } else { f }, "has already been taken")),
                None => return Err(server_error(e)),
            },
        };
        for tid in &tag_ids {
            sqlx::query("INSERT INTO articles_article_tags (article_id, tag_id) VALUES ($1, $2)").bind(id).bind(tid).execute(&mut *tx).await.or_500()?;
        }
        tx.commit().await.or_500()?;
        let a = one_article(db, Filter { id: Some(id), ..Default::default() }, Some(me.id)).await?;
        Ok(json_resp(StatusCode::CREATED, &json!({"article": article_json(&a, true)})))
    }
    .await)
}

pub async fn update_article(ctx: Ctx, slug: &str) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let Some(inner) = v::unwrap_body(&b, "article", &mut errs) else { return Err(invalid(&errs)) };
        let mut opt = |f: &str| {
            let r = v::opt_str(&inner, f, &mut errs);
            if let Some(OptStr::Str(s)) = &r {
                if s.is_empty() {
                    errs.add(f, v::BLANK);
                }
            }
            r
        };
        let title = opt("title");
        let summary = opt("description");
        let content = opt("body");
        let tags = v::tag_list(&inner, &mut errs);
        if !errs.is_empty() {
            return Err(invalid(&errs));
        }
        let (Some(title), Some(summary), Some(content), Ok(tags)) = (title, summary, content, tags) else { return Err(invalid(&errs)) };
        let db = &ctx.app.db;
        let mut a = one_article(db, Filter { slug: Some(slug), ..Default::default() }, Some(me.id)).await?;
        if a.author_id != me.id {
            return Err(error(StatusCode::FORBIDDEN, "article", "forbidden"));
        }
        // A field sent as null is set to NULL, which the database refuses (the original's 500).
        let set = |cur: &mut String, val: OptStr| -> Result<bool, Response> {
            match val {
                OptStr::Unset => Ok(false),
                OptStr::Null => Err(server_error("null value in a NOT NULL column")),
                OptStr::Str(s) => {
                    *cur = s;
                    Ok(true)
                }
            }
        };
        let title_set = set(&mut a.title, title)?;
        let summary_set = set(&mut a.summary, summary)?;
        let content_set = set(&mut a.content, content)?;
        let tag_ids = match &tags {
            Some(names) => Some(get_or_create_tags(db, names).await?),
            None => None,
        };
        // save() always recomputes the slug; it is written only when the title changed.
        a.slug = unique_slug(db, &a.title, Some(a.id)).await?;
        let mut tx = db.begin().await.or_500()?;
        let (updated,): (DateTime<Utc>,) = sqlx::query_as(
            "UPDATE articles_article SET title = CASE WHEN $1 THEN $2 ELSE title END, slug = CASE WHEN $1 THEN $3 ELSE slug END,
               summary = CASE WHEN $4 THEN $5 ELSE summary END, content = CASE WHEN $6 THEN $7 ELSE content END, updated = now()
             WHERE id = $8 RETURNING updated",
        )
        .bind(title_set)
        .bind(&a.title)
        .bind(&a.slug)
        .bind(summary_set)
        .bind(&a.summary)
        .bind(content_set)
        .bind(&a.content)
        .bind(a.id)
        .fetch_one(&mut *tx)
        .await
        .or_500()?;
        a.updated = updated;
        if let (Some(ids), Some(names)) = (&tag_ids, &tags) {
            sqlx::query("DELETE FROM articles_article_tags WHERE article_id = $1 AND NOT (tag_id = ANY($2))").bind(a.id).bind(ids).execute(&mut *tx).await.or_500()?;
            for tid in ids {
                sqlx::query("INSERT INTO articles_article_tags (article_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING").bind(a.id).bind(tid).execute(&mut *tx).await.or_500()?;
            }
            let mut t: Vec<String> = names.clone();
            t.sort();
            t.dedup();
            a.tags = t;
        }
        tx.commit().await.or_500()?;
        Ok(json_resp(StatusCode::OK, &json!({"article": article_json(&a, true)})))
    }
    .await)
}

pub async fn delete_article(ctx: Ctx, slug: &str) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let db = &ctx.app.db;
        let row: Option<(i64, i64)> = sqlx::query_as("SELECT id, author_id FROM articles_article WHERE slug = $1").bind(slug).fetch_optional(db).await.or_500()?;
        let (id, author) = row.ok_or_else(|| error(StatusCode::NOT_FOUND, "article", "not found"))?;
        if author != me.id {
            return Err(error(StatusCode::FORBIDDEN, "article", "forbidden"));
        }
        // Django deletes the dependent rows itself (the foreign keys have no ON DELETE CASCADE).
        let mut tx = db.begin().await.or_500()?;
        for sql in [
            "DELETE FROM comments_comment WHERE article_id = $1",
            "DELETE FROM articles_article_favorites WHERE article_id = $1",
            "DELETE FROM articles_article_tags WHERE article_id = $1",
            "DELETE FROM articles_article WHERE id = $1",
        ] {
            sqlx::query(sql).bind(id).execute(&mut *tx).await.or_500()?;
        }
        tx.commit().await.or_500()?;
        Ok(no_content())
    }
    .await)
}

pub async fn favorite(ctx: Ctx, slug: &str, add: bool) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let db = &ctx.app.db;
        let a = one_article(db, Filter { slug: Some(slug), ..Default::default() }, Some(me.id)).await?;
        if add && a.favorited {
            // INTENTIONAL DIFFERENCE: the original returns this 409 from a route that only
            // declares 200 and 404, so Ninja turns it into a 500.
            return Err(error(StatusCode::CONFLICT, "body", "Already Favourited Article"));
        }
        if !add && !a.favorited {
            return Err(error(StatusCode::NOT_FOUND, "article", "not found"));
        }
        let sql = if add {
            "INSERT INTO articles_article_favorites (article_id, user_id) VALUES ($1, $2)"
        } else {
            "DELETE FROM articles_article_favorites WHERE article_id = $1 AND user_id = $2"
        };
        sqlx::query(sql).bind(a.id).bind(me.id).execute(db).await.or_500()?;
        let a = one_article(db, Filter { id: Some(a.id), ..Default::default() }, Some(me.id)).await?;
        Ok(json_resp(StatusCode::OK, &json!({"article": article_json(&a, true)})))
    }
    .await)
}

pub async fn tags(ctx: Ctx) -> Response {
    done(async {
        // No ORDER BY, like `Tag.objects.all()`.
        let rows: Vec<(String,)> = sqlx::query_as("SELECT name FROM articles_tag").fetch_all(&ctx.app.db).await.or_500()?;
        let names: Vec<String> = rows.into_iter().map(|(n,)| n).collect();
        Ok(json_resp(StatusCode::OK, &json!({"tags": names})))
    }
    .await)
}

// ---------- comments ----------

async fn article_id(db: &PgPool, slug: &str) -> Result<(i64, i64), Response> {
    let row: Option<(i64, i64)> = sqlx::query_as("SELECT id, author_id FROM articles_article WHERE slug = $1").bind(slug).fetch_optional(db).await.or_500()?;
    row.ok_or_else(|| error(StatusCode::NOT_FOUND, "article", "not found"))
}

fn comment_json(body: &str, created: &DateTime<Utc>, updated: &DateTime<Utc>, author: Value, id: i64) -> Value {
    json!({"body": body, "createdAt": dt(created), "updatedAt": dt(updated), "author": author, "id": id})
}

pub async fn list_comments(ctx: Ctx, slug: &str) -> Response {
    done(async {
        let viewer = optional(&ctx).await?.map(|u| u.id);
        let db = &ctx.app.db;
        let (aid, _) = article_id(db, slug).await?;
        let rows: Vec<(i64, String, DateTime<Utc>, DateTime<Utc>, String, String, Option<String>, bool)> = sqlx::query_as(
            "SELECT c.id, c.content, c.created, c.updated, u.username, u.bio, u.image,
               ($2::bigint IS NOT NULL AND EXISTS(SELECT 1 FROM accounts_user_followers fl WHERE fl.from_user_id = c.author_id AND fl.to_user_id = $2))
             FROM comments_comment c JOIN accounts_user u ON u.id = c.author_id WHERE c.article_id = $1 ORDER BY c.created DESC",
        )
        .bind(aid)
        .bind(viewer)
        .fetch_all(db)
        .await
        .or_500()?;
        let list: Vec<Value> = rows
            .iter()
            .map(|(id, content, created, updated, username, bio, image, following)| {
                comment_json(content, created, updated, profile_json(*following, bio, image.as_deref(), username), *id)
            })
            .collect();
        Ok(json_resp(StatusCode::OK, &json!({"comments": list})))
    }
    .await)
}

pub async fn create_comment(ctx: Ctx, slug: &str) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let b = body(&ctx)?;
        let mut errs = Errors::default();
        let Some(inner) = v::unwrap_body(&b, "comment", &mut errs) else { return Err(invalid(&errs)) };
        let Some(text) = v::req_str(&inner, "body", &mut errs) else { return Err(invalid(&errs)) };
        if text.is_empty() {
            errs.add("body", v::BLANK);
            return Err(invalid(&errs));
        }
        let db = &ctx.app.db;
        let (aid, _) = article_id(db, slug).await?;
        let (id, created, updated): (i64, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
            "INSERT INTO comments_comment (content, created, updated, article_id, author_id) VALUES ($1, now(), now(), $2, $3) RETURNING id, created, updated",
        )
        .bind(&text)
        .bind(aid)
        .bind(me.id)
        .fetch_one(db)
        .await
        .or_500()?;
        let author = profile_json(false, &me.bio, me.image.as_deref(), &me.username);
        Ok(json_resp(StatusCode::CREATED, &json!({"comment": comment_json(&text, &created, &updated, author, id)})))
    }
    .await)
}

pub async fn delete_comment(ctx: Ctx, slug: &str, raw_id: &str) -> Response {
    done(async {
        let me = require(&ctx).await?;
        let Some(cid) = v::parse_int(raw_id) else {
            let mut errs = Errors::default();
            errs.add("comment_id", v::NOT_INT);
            return Err(invalid(&errs));
        };
        let db = &ctx.app.db;
        article_id(db, slug).await?;
        // Like the original, the comment is found by id alone; its own article decides access.
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT c.author_id, a.author_id FROM comments_comment c JOIN articles_article a ON a.id = c.article_id WHERE c.id = $1",
        )
        .bind(cid)
        .fetch_optional(db)
        .await
        .or_500()?;
        let (comment_author, article_author) = row.ok_or_else(|| error(StatusCode::NOT_FOUND, "comment", "not found"))?;
        if comment_author != me.id && article_author != me.id {
            return Err(error(StatusCode::FORBIDDEN, "comment", "forbidden"));
        }
        sqlx::query("DELETE FROM comments_comment WHERE id = $1").bind(cid).execute(db).await.or_500()?;
        Ok(no_content())
    }
    .await)
}
