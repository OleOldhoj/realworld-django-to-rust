# Edge cases outside the official RealWorld suite, recorded from the original to pin its behaviour.
POST {{host}}/api/users
{"user": {"username": "x_{{uid}}", "email": "X_{{uid}}@Example.COM", "password": "password123"}}
HTTP *
[Captures]
token: jsonpath "$.user.token"

POST {{host}}/api/users
{"user": {"username": "y_{{uid}}", "email": "y_{{uid}}@example.com", "password": "password123"}}
HTTP *
[Captures]
token2: jsonpath "$.user.token"

# bad / odd tokens
GET {{host}}/api/user
Authorization: Token not.a.jwt
HTTP *

GET {{host}}/api/user
Authorization: Basic abc
HTTP *

GET {{host}}/api/articles/feed
Authorization: Bearer {{token}}
HTTP *

GET {{host}}/api/profiles/x_{{uid}}
Authorization: Token garbage
HTTP *

# body problems
POST {{host}}/api/users
Content-Type: application/json
```
{not json
```
HTTP *

POST {{host}}/api/users
{"username": "nowrap"}
HTTP *

POST {{host}}/api/users
{"user": {"username": "z_{{uid}}"}}
HTTP *

POST {{host}}/api/users
{"user": {"username": 5, "email": "z_{{uid}}@example.com", "password": "password123"}}
HTTP *

POST {{host}}/api/users/login
{"user": {"email": "x_{{uid}}@example.com", "password": "password123"}}
HTTP *

POST {{host}}/api/users/login
{"user": {"email": "X_{{uid}}@example.com", "password": "password123"}}
HTTP *

POST {{host}}/api/users/login
{"user": {"email": "nobody_{{uid}}@example.com", "password": "password123"}}
HTTP *

# articles: unicode, duplicates, tags, paging
POST {{host}}/api/articles
Authorization: Token {{token}}
{"article": {"title": "Ærø Øl – Café ☕ {{uid}}", "description": "æøå", "body": "Unicode body 🚀", "tagList": ["zeta", "Alpha", "beta", "beta"]}}
HTTP *
[Captures]
uslug: jsonpath "$.article.slug"

POST {{host}}/api/articles
Authorization: Token {{token}}
{"article": {"title": "Same Title {{uid}}", "description": "d", "body": "b"}}
HTTP *

POST {{host}}/api/articles
Authorization: Token {{token}}
{"article": {"title": "Same Title {{uid}}", "description": "d", "body": "b"}}
HTTP *

POST {{host}}/api/articles
Authorization: Token {{token}}
{"article": {"title": "Missing body {{uid}}", "description": "d"}}
HTTP *

POST {{host}}/api/articles
Authorization: Token {{token}}
{"article": {"title": 12, "description": "d", "body": "b"}}
HTTP *

GET {{host}}/api/articles/{{uslug}}
HTTP *

GET {{host}}/api/articles?limit=1&offset=1&author=x_{{uid}}
HTTP *

GET {{host}}/api/articles?limit=abc
HTTP *

GET {{host}}/api/articles?offset=-1&author=x_{{uid}}
HTTP *

GET {{host}}/api/articles?limit=0&author=x_{{uid}}
HTTP *

GET {{host}}/api/articles?tag=zeta
HTTP *

GET {{host}}/api/articles?favorited=y_{{uid}}
HTTP *

GET {{host}}/api/tags
HTTP *

# favorites and follows edge cases
POST {{host}}/api/articles/{{uslug}}/favorite
Authorization: Token {{token2}}
HTTP *

POST {{host}}/api/articles/{{uslug}}/favorite
Authorization: Token {{token2}}
HTTP *

GET {{host}}/api/articles?favorited=y_{{uid}}
Authorization: Token {{token2}}
HTTP *

DELETE {{host}}/api/articles/{{uslug}}/favorite
Authorization: Token {{token}}
HTTP *

POST {{host}}/api/profiles/x_{{uid}}/follow
Authorization: Token {{token}}
HTTP *

POST {{host}}/api/profiles/x_{{uid}}/follow
Authorization: Token {{token2}}
HTTP *

POST {{host}}/api/profiles/x_{{uid}}/follow
Authorization: Token {{token2}}
HTTP *

GET {{host}}/api/profiles/x_{{uid}}
Authorization: Token {{token2}}
HTTP *

GET {{host}}/api/articles/feed?limit=1
Authorization: Token {{token2}}
HTTP *

GET {{host}}/api/articles/{{uslug}}/comments
Authorization: Token {{token2}}
HTTP *

DELETE {{host}}/api/profiles/y_{{uid}}/follow
Authorization: Token {{token}}
HTTP *

PUT {{host}}/api/articles/{{uslug}}
Authorization: Token {{token}}
{"article": {"title": "Renamed Ærø {{uid}}", "tagList": []}}
HTTP *

PUT {{host}}/api/articles/{{uslug}}
Authorization: Token {{token}}
{"article": {"title": ""}}
HTTP *

PUT {{host}}/api/user
Authorization: Token {{token}}
{"user": {"username": "y_{{uid}}"}}
HTTP *

PUT {{host}}/api/user
Authorization: Token {{token}}
{"user": {"email": "Y_{{uid}}@example.com"}}
HTTP *

PUT {{host}}/api/user
Authorization: Token {{token}}
{"user": {"bio": "Bio with \"quotes\" and \\ and ünïcödé"}}
HTTP *

POST {{host}}/api/articles/{{uslug}}/comments
Authorization: Token {{token}}
{"comment": {}}
HTTP *

GET {{host}}/api/nope
HTTP *
