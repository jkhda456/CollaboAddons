---
name: sql-databases
description: Query and change SQL databases (PostgreSQL, MySQL/MariaDB, SQL Server, Oracle, SQLite, ClickHouse, Cassandra, Snowflake, BigQuery, Trino and ~50 more) from the shell with `c-sql` - open a session once, then run statements and psql-style meta commands (\dt, \d table) one command at a time over a connection that stays open; results as tables, CSV, TSV or JSON. Use whenever a task needs a database; do not write Python or install clients for it.
---

# SQL databases with c-sql

`c-sql` keeps a database connection open as a named **session** between commands, so state
carries over (transactions, `SET`, temp tables, variables). It is usql underneath: its drivers,
meta commands and formats. Full guide: `/usr/share/doc/c-sql/AGENTS.md` — read it before the
first larger task. `c-sql help`, `c-sql drivers`.

## Steps

1. **Open** (password from a variable, never on the command line):
   `PW=... c-sql open db 'postgres://user@host:5432/name?sslmode=disable' --password-env PW`
   (`mysql://user@host/db`, `sqlserver://user@host?database=db`, `oracle://user@host/svc`,
   `sqlite3:file.db`, `clickhouse://host:9000/db`, `csvq:dir` ...). A database on the computer
   running the sandbox is host `192.0.2.1` (needs the sandbox's allow-loopback).
2. **Look**: `c-sql run db '\dt'`, `c-sql run db '\d orders'` (`\dn`, `\l`, `\dv`, `\df`).
3. **Query**: `c-sql run db "select ..."`; for data you will use: `--json`, `--csv`, `--tsv`,
   `-t` (rows only), `-o FILE`; `-x` for wide rows; `--timeout 60` for anything that may be slow;
   long SQL from a here-document: `c-sql run db <<'SQL' ... SQL` or `-f file.sql`.
4. **Change** carefully: `c-sql run db "begin; update ...;"`, check with a select, then
   `c-sql run db commit` (or `rollback`). `-1` runs a script in one transaction.
5. `c-sql list` shows sessions; `c-sql close db` when done.

## Notes

- Exit status: 0 ok, 1 a statement failed (error on stderr), 2 usage, 3 timed out, 4 no such
  session (open it again), 5 cannot connect, 130 cancelled.
- Requests run one at a time across sessions; `c-sql cancel NAME` stops a long one.
- After a timeout, drivers other than PostgreSQL's may reconnect and lose session settings and an
  open transaction (the next command says so).
- `usql DSN -c 'SQL'` / `-f file.sql` also works for one-off scripts.
