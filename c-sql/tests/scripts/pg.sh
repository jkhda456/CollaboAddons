#!/bin/sh
# PostgreSQL through c-sql ($PG_DSN, password in $PG_PW); see sqlite.sh.
q() { printf '$ c-sql %s\n' "$*"; $CSQL "$@"; echo "[exit $?]"; }
echo "\$ c-sql open pg \$PG_DSN --password-env PG_PW"
$CSQL open pg "$PG_DSN" --password-env PG_PW | sed 's/(PostgreSQL .*/(PostgreSQL ...)/'; echo "[exit $?]"
q run pg "drop table if exists csql_items; create table csql_items (id serial primary key, name text, price numeric(8,2), tags text[], meta jsonb, at timestamptz default '2024-05-01 12:00:00+00')"
q run pg "insert into csql_items (name, price, tags, meta) values ('pen', 1.5, '{a,b}', '{\"k\": 1}'), ('book', 12.25, null, null)"
q run pg "select id, name, price, tags, meta from csql_items order by id"
q run pg --json "select id, name, price from csql_items order by id"
q run pg --csv "select name, price from csql_items order by id"
q run pg '\d csql_items'
q run pg "set application_name = 'c-sql test'; set search_path = public"
q run pg "show application_name"
q run pg --timeout 1 "select pg_sleep(3)"
q run pg "show application_name"
q run pg "begin; insert into csql_items(name) values ('ink');"
q run pg "select count(*) from csql_items"
q run pg "select 1/0"
q run pg "select count(*) from csql_items"
q run pg "rollback"
q run pg "select count(*) from csql_items"
q run pg --set n=2 "select generate_series(1, :n) as g"
q run pg "create temp table scratch as select 7 as v"
q run pg "select v from scratch"
q run pg "drop table csql_items"
q close pg
