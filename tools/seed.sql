--
-- PostgreSQL database dump
--

\restrict rfTanwIKxKzmyYaQJ5k9Flxo73wCMaFSbWutgEd9PRuCoAJvoZETf3SMGosouxA

-- Dumped from database version 16.16
-- Dumped by pg_dump version 16.16

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Data for Name: django_content_type; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.django_content_type (id, app_label, model) FROM stdin;
1	admin	logentry
2	auth	permission
3	auth	group
4	contenttypes	contenttype
5	sessions	session
6	jwt_ninja	session
7	accounts	user
8	articles	article
9	articles	tag
10	comments	comment
\.


--
-- Data for Name: auth_permission; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.auth_permission (id, name, content_type_id, codename) FROM stdin;
1	Can add log entry	1	add_logentry
2	Can change log entry	1	change_logentry
3	Can delete log entry	1	delete_logentry
4	Can view log entry	1	view_logentry
5	Can add permission	2	add_permission
6	Can change permission	2	change_permission
7	Can delete permission	2	delete_permission
8	Can view permission	2	view_permission
9	Can add group	3	add_group
10	Can change group	3	change_group
11	Can delete group	3	delete_group
12	Can view group	3	view_group
13	Can add content type	4	add_contenttype
14	Can change content type	4	change_contenttype
15	Can delete content type	4	delete_contenttype
16	Can view content type	4	view_contenttype
17	Can add session	5	add_session
18	Can change session	5	change_session
19	Can delete session	5	delete_session
20	Can view session	5	view_session
21	Can add JWT Session	6	add_session
22	Can change JWT Session	6	change_session
23	Can delete JWT Session	6	delete_session
24	Can view JWT Session	6	view_session
25	Can add user	7	add_user
26	Can change user	7	change_user
27	Can delete user	7	delete_user
28	Can view user	7	view_user
29	Can add article	8	add_article
30	Can change article	8	change_article
31	Can delete article	8	delete_article
32	Can view article	8	view_article
33	Can add tag	9	add_tag
34	Can change tag	9	change_tag
35	Can delete tag	9	delete_tag
36	Can view tag	9	view_tag
37	Can add comment	10	add_comment
38	Can change comment	10	change_comment
39	Can delete comment	10	delete_comment
40	Can view comment	10	view_comment
\.


--
-- Data for Name: django_migrations; Type: TABLE DATA; Schema: public; Owner: -
--

COPY public.django_migrations (id, app, name, applied) FROM stdin;
1	contenttypes	0001_initial	2026-12-19 04:40:30.533043+00
2	contenttypes	0002_remove_content_type_name	2026-12-19 04:40:30.541498+00
3	auth	0001_initial	2026-12-19 04:40:30.687976+00
4	auth	0002_alter_permission_name_max_length	2026-12-19 04:40:30.696228+00
5	auth	0003_alter_user_email_max_length	2026-12-19 04:40:30.712918+00
6	auth	0004_alter_user_username_opts	2026-12-19 04:40:30.725051+00
7	auth	0005_alter_user_last_login_null	2026-12-19 04:40:30.741503+00
8	auth	0006_require_contenttypes_0002	2026-12-19 04:40:30.746222+00
9	auth	0007_alter_validators_add_error_messages	2026-12-19 04:40:30.771322+00
10	auth	0008_alter_user_username_max_length	2026-12-19 04:40:30.778556+00
11	auth	0009_alter_user_last_name_max_length	2026-12-19 04:40:30.788635+00
12	auth	0010_alter_group_name_max_length	2026-12-19 04:40:30.801153+00
13	auth	0011_update_proxy_permissions	2026-12-19 04:40:30.817807+00
14	auth	0012_alter_user_first_name_max_length	2026-12-19 04:40:30.825629+00
15	accounts	0001_initial	2026-12-19 04:40:30.937755+00
16	accounts	0002_rename_name_user_username	2026-12-19 04:40:30.950644+00
17	accounts	0003_alter_user_username	2026-12-19 04:40:30.971664+00
18	admin	0001_initial	2026-12-19 04:40:31.002442+00
19	admin	0002_logentry_remove_auto_add	2026-12-19 04:40:31.015242+00
20	admin	0003_logentry_add_action_flag_choices	2026-12-19 04:40:31.048338+00
21	articles	0001_initial	2026-12-19 04:40:31.168128+00
22	articles	0002_alter_article_updated	2026-12-19 04:40:31.189317+00
23	articles	0003_replace_taggit_with_tags	2026-12-19 04:40:31.324864+00
24	articles	0004_drop_taggit_tables	2026-12-19 04:40:31.354735+00
25	comments	0001_initial	2026-12-19 04:40:31.39526+00
26	jwt_ninja	0001_initial	2026-12-19 04:40:31.428218+00
27	jwt_ninja	0002_session_refresh_token_rotation	2026-12-19 04:40:31.475792+00
28	jwt_ninja	0003_session_location_session_user_agent	2026-12-19 04:40:31.510996+00
29	sessions	0001_initial	2026-12-19 04:40:31.527011+00
\.


--
-- Name: auth_permission_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.auth_permission_id_seq', 40, true);


--
-- Name: django_content_type_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.django_content_type_id_seq', 10, true);


--
-- Name: django_migrations_id_seq; Type: SEQUENCE SET; Schema: public; Owner: -
--

SELECT pg_catalog.setval('public.django_migrations_id_seq', 29, true);


--
-- PostgreSQL database dump complete
--

\unrestrict rfTanwIKxKzmyYaQJ5k9Flxo73wCMaFSbWutgEd9PRuCoAJvoZETf3SMGosouxA

