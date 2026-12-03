#!/bin/sh
# Checks only the guest has (tests/test_guest.py reads the CHECK lines): what the add-on installs,
# usql itself, the server starting and stopping, SQLite statements stopped by a timeout, by
# `c-sql cancel` and by Ctrl-C, sessions with settings of their own, the password kept out of
# sight, and (with the python image) a WAL database shared with Python's sqlite3.
ok() { echo "CHECK $1: ok"; }
bad() { echo "CHECK $1: FAIL $2"; }

if [ -x /usr/bin/usql ] && [ -x /usr/bin/c-sql ] && [ -f /usr/share/doc/c-sql/AGENTS.md ] &&
   [ -f /etc/codex/skills/sql-databases/SKILL.md ] && [ -f /root/.agent/skills/sql-databases/SKILL.md ] &&
   [ -f /root/.claude/skills/sql-databases/SKILL.md ]; then ok installed; else bad installed "files missing"; fi
v=$(usql --version 2>&1); case "$v" in "usql 0."*) ok usql-version ;; *) bad usql-version "$v" ;; esac
out=$(usql sqlite3:direct.db -c "create table x(a); insert into x values (1),(2); select sum(a) as s from x" 2>&1)
echo "$out" | grep -q "^ 3$" && ok usql-direct || bad usql-direct "$out"
c-sql version | grep -q "^c-sql " && ok c-sql-version || bad c-sql-version
c-sql list | grep -q "no sessions" && ok list-without-server || bad list-without-server
c-sql run x "select 1" 2>/dev/null; s=$?; [ $s = 4 ] && ok run-without-server || bad run-without-server "$s"

c-sql open lite sqlite3:extra.db >start.out 2>&1 && ok open-starts-server || bad open-starts-server "$(cat start.out)"
c-sql status | grep -q "^pid:" && ok status || bad status "$(c-sql status 2>&1)"

INF="with recursive c(x) as (select 1 union all select x + 1 from c) select count(*) from c"
c-sql run lite --timeout 2 "$INF" >/dev/null 2>t.err; s=$?
[ $s = 3 ] && ok sqlite-timeout || bad sqlite-timeout "$s $(cat t.err)"
c-sql run lite "select 'alive' as a" | grep -q alive && ok session-after-timeout || bad session-after-timeout

c-sql run lite "$INF" >/dev/null 2>c.err &
p=$!
sleep 2
c-sql cancel lite >/dev/null 2>&1
wait $p; s=$?
[ $s = 130 ] && ok sqlite-cancel || bad sqlite-cancel "$s $(cat c.err)"

c-sql run lite "$INF" >/dev/null 2>i.err &
p=$!
sleep 2
kill -INT $p
wait $p; s=$?
[ $s = 130 ] && ok sqlite-interrupt || bad sqlite-interrupt "$s $(cat i.err)"
c-sql run lite "select 'alive' as a" | grep -q alive && ok session-after-cancel || bad session-after-cancel

c-sql open lite2 sqlite3:extra2.db >/dev/null
c-sql run lite '\pset format csv' >/dev/null
o1=$(c-sql run lite "select 1 as x")
o2=$(c-sql run lite2 "select 1 as x")
[ "$o1" = "$(printf 'x\n1')" ] && echo "$o2" | grep -q -- "---" && ok separate-settings || bad separate-settings "$o1 / $o2"

if [ -n "${PG_DSN:-}" ]; then
  c-sql open pgsecret "$PG_DSN" --password-env PG_PW >/dev/null 2>&1
  l=$(c-sql list)
  echo "$l" | grep -q "pgsecret" && ! echo "$l" | grep -q "$PG_PW" && ok password-hidden || bad password-hidden "$l"
  c-sql close pgsecret >/dev/null
  PG_PW=wrong c-sql open pgbad "$PG_DSN" --password-env PG_PW >/dev/null 2>b.err; s=$?
  [ $s = 5 ] && ok bad-password || bad bad-password "$s $(cat b.err)"
fi

if command -v python3 >/dev/null 2>&1; then
  c-sql open wal sqlite3:wal.db >/dev/null
  c-sql run wal "pragma journal_mode=wal; create table w(v); insert into w values ('from c-sql')" >/dev/null
  py=$(python3 -c "import sqlite3; c=sqlite3.connect('wal.db'); print(c.execute('select v from w').fetchone()[0]); c.execute(\"insert into w values ('from python')\"); c.commit()" 2>&1)
  [ "$py" = "from c-sql" ] && ok python-reads-wal || bad python-reads-wal "$py"
  n=$(c-sql run wal -t --csv "select count(*) from w")
  [ "$n" = 2 ] && ok c-sql-reads-python || bad c-sql-reads-python "$n"
fi

c-sql stop | grep -q stopping && ok stop || bad stop
sleep 2
c-sql list | grep -q "no sessions" && ok stopped || bad stopped "$(c-sql list 2>&1)"
