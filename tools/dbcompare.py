"""Compare what the original and the build left in their databases after the same replay.
Run-specific values (password salts, session ids, timestamps, random slug suffixes) are
reduced to their shape; everything else must be equal row for row."""
import re, subprocess, sys

QUERIES = {
    "users": "SELECT id, email, username, bio, coalesce(image,'<null>'), is_active, is_staff, is_superuser, split_part(password,'$',1)||'$'||split_part(password,'$',2) FROM accounts_user ORDER BY id",
    "articles": "SELECT id, title, summary, content, regexp_replace(slug,'-[0-9a-f]{8}$','-<suffix>'), author_id, created <= updated FROM articles_article ORDER BY id",
    "tags": "SELECT id, name FROM articles_tag ORDER BY id",
    "article_tags": "SELECT article_id, tag_id FROM articles_article_tags ORDER BY 1, 2",
    "favorites": "SELECT article_id, user_id FROM articles_article_favorites ORDER BY 1, 2",
    "followers": "SELECT from_user_id, to_user_id FROM accounts_user_followers ORDER BY 1, 2",
    "comments": "SELECT id, content, article_id, author_id FROM comments_comment ORDER BY id",
    "sessions per user": "SELECT user_id, count(*), bool_and(length(id) = 43), bool_and(abs(extract(epoch from expired_at - created_at) - 365*3600) < 1), bool_and(ip_address = '127.0.0.1') FROM jwt_ninja_session GROUP BY user_id ORDER BY user_id",
}

def dump(db, q):
    out = subprocess.run(["psql", "-h", "127.0.0.1", "-U", "rw", "-At", db, "-c", q], capture_output=True, text=True,
                         env={"PGPASSWORD": "rw_case_pw", "PATH": "/usr/bin:/bin"}, check=True).stdout
    return out.splitlines()

a, b = sys.argv[1], sys.argv[2]
bad = 0
for name, q in QUERIES.items():
    ra, rb = dump(a, q), dump(b, q)
    same = ra == rb
    bad += not same
    print(f"{'OK  ' if same else 'DIFF'} {name}: {len(ra)} rows vs {len(rb)} rows")
    if not same:
        for x, y in zip(ra + [''] * len(rb), rb + [''] * len(ra)):
            if x != y:
                print("   ", x, "|", y)
print("database state matches" if not bad else f"{bad} tables differ")
sys.exit(1 if bad else 0)
