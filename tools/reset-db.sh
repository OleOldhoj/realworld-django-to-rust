#!/bin/sh
# Reset a case database to the freshly migrated Django schema (same tables for Django and Rust).
set -e
export PGPASSWORD=rw_case_pw
D="$(dirname "$0")"
psql -qh 127.0.0.1 -U rw "$1" -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;' >/dev/null
psql -qh 127.0.0.1 -U rw "$1" -f "$D/schema.sql" >/dev/null
psql -qh 127.0.0.1 -U rw "$1" -f "$D/seed.sql" >/dev/null
