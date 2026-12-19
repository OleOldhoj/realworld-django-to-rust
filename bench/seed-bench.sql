-- Benchmark data, the same database read by both apps: 200 users, 2,000 articles, 30 tags,
-- 3 tags per article, about 10,000 favorites, 6,000 comments, 2,000 follows.
INSERT INTO accounts_user (password, is_superuser, is_staff, is_active, date_joined, email, username, bio, image)
SELECT 'pbkdf2_sha256$1000000$egD3L9MNrlNJ4esHpB6ish$D12gkOhmlom4ok8hKDJNB4FfY2BdT7OeCCy1EUL4nTQ=', false, false, true, now(), 'user'||g||'@example.com', 'user'||g,
       CASE WHEN g % 3 = 0 THEN '' ELSE 'Writer number '||g END,
       CASE WHEN g % 2 = 0 THEN 'https://example.com/avatars/'||g||'.jpg' END
FROM generate_series(1, 200) g;
INSERT INTO articles_tag (name) SELECT 'tag'||g FROM generate_series(1, 30) g;
INSERT INTO articles_article (title, summary, content, created, updated, slug, author_id)
SELECT 'Article number '||g, 'A short description of article '||g, repeat('Body text of article '||g||'. ', 40),
       now() - (g||' minutes')::interval, now() - (g||' minutes')::interval, 'article-number-'||g, 1 + (g % 200)
FROM generate_series(1, 2000) g;
INSERT INTO articles_article_tags (article_id, tag_id)
SELECT a.id, 1 + ((a.id * k * 7) % 30) FROM articles_article a, generate_series(1, 3) k ON CONFLICT DO NOTHING;
INSERT INTO articles_article_favorites (article_id, user_id)
SELECT a.id, 1 + ((a.id * k * 13) % 200) FROM articles_article a, generate_series(1, 5) k ON CONFLICT DO NOTHING;
INSERT INTO comments_comment (content, created, updated, article_id, author_id)
SELECT 'Comment '||k||' on article '||a.id, now() - (k||' seconds')::interval, now() - (k||' seconds')::interval, a.id, 1 + ((a.id + k) % 200)
FROM articles_article a, generate_series(1, 3) k;
INSERT INTO accounts_user_followers (from_user_id, to_user_id)
SELECT 1 + ((u.id * k * 17) % 200), u.id FROM accounts_user u, generate_series(1, 10) k WHERE 1 + ((u.id * k * 17) % 200) <> u.id ON CONFLICT DO NOTHING;
ANALYZE;
