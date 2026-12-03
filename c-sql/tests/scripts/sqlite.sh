#!/bin/sh
# SQLite through c-sql: run in an empty directory, with $CSQL the c-sql command. The output must
# be the same in the guest and natively (tests/test_guest.py compares them).
q() { printf '$ c-sql %s\n' "$*"; $CSQL "$@"; echo "[exit $?]"; }
q open lite sqlite3:test.db
q run lite "create table people (id integer primary key, name text not null, born date, score real, photo blob)"
q run lite "insert into people (name, born, score, photo) values ('alice', '1990-01-02', 9.5, x'deadbeef'), ('bob', null, 7.25, null), ('carol', '2001-12-31 10:20:30', null, x'')"
q run lite "select * from people order by id"
q run lite --csv "select id, name, score from people order by id"
q run lite --tsv -t "select name, score from people order by id"
q run lite --json "select id, name, score from people order by id"
q run lite -x "select * from people where id = 1"
q run lite --format markdown "select id, name from people order by id"
q run lite --format vertical "select id, name from people where id = 2"
q run lite '\dt'
q run lite '\d people'
q run lite --set who=bob "select id from people where name = :'who'"
q run lite "select * from nosuch"
q run lite "select 1 as a; select * from nosuch; select 2 as b"
q run lite --on-error-stop "select 1 as a; select * from nosuch; select 2 as b"
q run lite "begin; delete from people;"
q run lite "select count(*) from people"
q run lite "rollback"
q run lite "select count(*) from people"
printf 'select upper(name) as n from people order by 1;\n\\pset format csv\nselect 1 as x;\n' > script.sql
q run lite -f script.sql
q run lite "select 42 as answer"
q run lite '\pset format aligned'
echo '$ c-sql run lite <<SQL'
$CSQL run lite <<'SQL'
insert into people(name) values ('it''s');
select name from people where name like 'it%';
SQL
echo "[exit $?]"
q run lite -o out.csv --csv "select id, name from people order by id"
cat out.csv
q run lite -1 "insert into people(name) values ('dave'); insert into people(id, name) values (1, 'dup');"
q run lite "select count(*) from people where name = 'dave'"
q run lite -q "insert into people(name) values ('erin')"
q run lite "select json_object('a', 1, 'b', json_array(1, 2)) as j, abs(-3) as a, typeof(1.5) as t"
q run lite --null '(null)' "select null as n, 1 as one"
q run lite "select hex(photo) as h, length(photo) as l from people order by id"
q run lite "create table t2 as select 1 as x; drop table t2"
q run lite "pragma journal_mode=wal"
echo '$ c-sql info lite --json'
$CSQL info lite --json | grep -v '"opened"\|"idle'; echo "[exit $?]"
q open lite sqlite3:other.db
q open lite sqlite3:other.db --replace --quiet
q run lite '\dt'
q close lite
q run lite "select 1"
q close lite
