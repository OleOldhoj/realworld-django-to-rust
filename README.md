# RealWorld: Django to Rust, proven by replay

This repo holds a Rust port of a real Django app. It also holds everything we used to check that the port behaves the same as the original.

- **Original:** [c4ffein/realworld-django-ninja](https://github.com/c4ffein/realworld-django-ninja) at commit `33b88f1`. It runs Django 5.2, django-ninja 1.4, Pydantic 2 and Postgres, and implements the [RealWorld](https://github.com/gothinkster/realworld) "Conduit" API (19 endpoints: users, profiles, articles, comments, favourites, tags, feed).
- **Port:** Rust with axum 0.8 and sqlx 0.8. It uses **the same Postgres tables**, accepts the same password hashes and issues tokens Django accepts. Routes can therefore move from Django to Rust one at a time, behind a proxy.
- **Case page:** https://rustmigrate.com/case-realworld-django/

## Results

| Check | Result |
|---|---|
| Official RealWorld Hurl suite (157 requests), original | 157 / 157 |
| Official RealWorld Hurl suite (157 requests), Rust | 157 / 157 |
| Replay of 201 recorded requests (157 spec + 44 edge cases), original against itself | 201 / 201 |
| Same replay against Rust: status, key headers and body byte for byte | **197 / 201**. The 4 misses are the intentional fixes listed below |
| Database after the same replay, compared table by table (8 checks) | all equal |
| Mixed running: Rust logs in users made by Django; each app accepts the other's tokens | works |

### Speed and memory

Same machine, same seeded database (200 users, 2,000 articles, 6,000 comments). Django ran under gunicorn with 8 workers and persistent DB connections (`CONN_MAX_AGE=60`). Rust ran as one process with 16 DB connections. Load came from ApacheBench with 32 concurrent clients and no keep-alive, 10 s per route, 3 rounds alternating the apps. The table shows the median.

| Route | Django req/s | Rust req/s | Django p50 | Rust p50 | Speed-up |
|---|---:|---:|---:|---:|---:|
| Article list (home page) | 22.6 | 546.5 | 1140 ms | 55 ms | ×24 |
| Articles by tag | 11.8 | 521.5 | 789 ms | 56 ms | ×44 |
| Single article | 217.7 | 3859.4 | 116 ms | 7 ms | ×18 |
| Comments on an article | 223.3 | 2231.5 | 114 ms | 13 ms | ×10 |
| Profile | 753.3 | 5998.1 | 35 ms | 4 ms | ×8 |
| Tags | 875.5 | 3755.0 | 28 ms | 5 ms | ×4 |
| Personal feed (signed in) | 22.6 | 830.8 | 1284 ms | 35 ms | ×37 |

Neither app had a failed request. Memory (RSS of all the app's processes): Django used **514 MB** idle and at peak. Rust used **10 MB idle and 24 MB at peak**.

**Read these numbers with care.** The test server was shared and busy, with a load average of 45–57 on 8 cores during the run. That hurts both apps and makes single runs noisy. All runs are in `bench/bench-result.json`, and an earlier run on an older build is in `bench/bench-earlier-run.json` (×3 to ×17). The Rust memory figure was measured with `pgrep`, which also matched a second idle test instance, so if anything it is overstated. The ratios are what matter. Expect different absolute numbers on your hardware.

## What "the same" means here

The port does not aim for "close enough". It reproduces the original's output exactly:

- **JSON written the way Python's `json.dumps` writes it:** `", "` and `": "` separators, `\uXXXX` escapes for non-ASCII characters, and key order unchanged.
- **Timestamps in `DjangoJSONEncoder` format:** milliseconds, then `Z`, with no fraction when it is zero.
- **Slugs with Django's `slugify`:** NFKD normalisation, ASCII only, the same regexes, and the same random suffix when a slug is taken.
- **Emails normalised like `email-validator`.**
- **Pydantic's validation messages,** word for word, including union errors.
- **Passwords:** Django `pbkdf2_sha256` hashes (1,000,000 iterations).
- **Tokens:** `jwt-ninja` HS256 tokens, with the same `jwt_ninja_session` rows written to the database.
- **Headers:** the same security headers, `Vary`, CORS answers, 405 responses with Django's `Allow` lists, and Django's own 404 and 500 pages.

### Quirks kept on purpose

A migration should not change behaviour that clients may rely on, so these quirks stay:

- `GET /api/articles` ignores the token, so `favorited` and `following` are always false there.
- Following someone you already follow, or unfollowing someone you don't follow, returns `409` with body `null`.
- Updating an article returns the recomputed slug.
- Deleting a comment looks it up by id alone.
- Access tokens last 5 minutes, because the original's `JWT_NINJA` settings are never read.

### Intentional differences (the 4 replay misses)

In these four cases the original crashes with a `500` error page. The port returns a proper error instead:

| Request | Django | Rust |
|---|---|---|
| Invalid token on a route that needs sign-in | 500 | 401 `{"errors": {"token": ["is invalid"]}}` |
| `offset=-1`, or a negative `offset + limit` | 500 | 422 `Input should be greater than or equal to 0` |
| Favouriting an article twice | 500 | 409 `{"errors": {"body": ["Already Favourited Article"]}}` |
| `PUT /api/user` with a username or email that is taken | 500 | 409 `has already been taken` |

Each one is marked `INTENTIONAL DIFFERENCE` in `rust/src/api.rs`.

## Layout

```
rust/      the port (axum + sqlx)
tools/     recproxy.py (records traffic), replay.py, dbcompare.py, bench.py,
           schema.sql / seed.sql (Django's migrated schema), hurl/extras.hurl (44 edge cases)
replay/    the recording of the original, both replay results, the database comparison
bench/     benchmark results, the seed data and the Django settings used
```

## Reproduce

You need Postgres, Rust, Python 3.12, [Hurl](https://hurl.dev) and ApacheBench (`ab`).

1. Create two databases and load the schema:

   ```sh
   createuser rw -P            # the tools use password rw_case_pw
   createdb -O rw rw_django && createdb -O rw rw_rust
   tools/reset-db.sh rw_django && tools/reset-db.sh rw_rust
   ```

2. Run the original on port 8601, from its repo with its dependencies plus `gunicorn`:

   ```sh
   DATABASE_URL=postgresql://rw:rw_case_pw@127.0.0.1:5432/rw_django gunicorn config.wsgi -w 4 -b 127.0.0.1:8601
   ```

3. Build and run the port on port 8602. `JWT_SECRET_KEY` must be the original's `SECRET_KEY`:

   ```sh
   cd rust && cargo build --release
   DATABASE_URL=postgresql://rw:rw_case_pw@127.0.0.1:5432/rw_rust JWT_SECRET_KEY='<SECRET_KEY>' \
     BIND=127.0.0.1:8602 ./target/release/realworld-rust
   ```

4. Replay the recording against the port, then compare the databases:

   ```sh
   python3 -I tools/replay.py replay/recording-django.jsonl http://127.0.0.1:8602 my-result.json
   python3 -I tools/dbcompare.py rw_django rw_rust     # after replaying into both from a fresh reset
   ```

5. To make your own recording, put `tools/recproxy.py` in front of the original and send traffic through it, for example the official Hurl suite:

   ```sh
   python3 -I tools/recproxy.py 8600 http://127.0.0.1:8601 my-recording.jsonl
   HOST=http://127.0.0.1:8600 ./run-api-tests-hurl.sh      # from the realworld repo
   ```

6. Benchmark. Load `bench/seed-bench.sql` into a third database and run both apps against it: Django with `bench/settings_bench.py`, `-w 8` and `--pid`, on port 8611; Rust with `DB_POOL=16` on port 8612. Then run:

   ```sh
   python3 -I tools/bench.py my-bench.json 10 3
   ```

## About

This port was made by [Full Stack Partner](https://fullstackpartner.com) as a public case study for [rustmigrate.com](https://rustmigrate.com). That service moves PHP, Django, Rails and Node apps to Rust route by route, and proves every route by replaying recorded traffic.

MIT licensed, like the original. See `LICENSE`.
