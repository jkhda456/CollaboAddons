# SQL databases with c-sql (guide for agents)

`c-sql` talks to SQL databases (and some others) from the shell, **one command at a time, over
a connection that stays open**: open a session once, then run statements and usql's meta
commands against it as often as needed, each call a short command that prints its result and
exits with a status. The session keeps what a connection keeps — the open transaction, `SET`
values, the search path, temporary tables, usql variables — until it is closed.

It is [usql](https://github.com/xo/usql) underneath, built for this sandbox: the same drivers
(PostgreSQL, MySQL/MariaDB, SQL Server, Oracle, SQLite, ClickHouse, Cassandra, Snowflake,
BigQuery, Trino and about fifty more), the same psql-style meta commands (`\dt`, `\d table`,
`\l`, `\dn`, `\df`, ...) and the same output formats. `usql` itself is there too, for a whole
script in one go (`usql DSN -f file.sql`) or a person at the terminal.

## The loop

```sh
# 1. open a session (the password from a variable, never on the command line)
PGPASSWORD=... c-sql open app 'postgres://alice@db.example.com:5432/shop' --password-env PGPASSWORD
#    app: Connected with driver postgres (PostgreSQL 16.4 ...)

# 2. look at the schema
c-sql run app '\dt'                  # tables (\dt sales.* for one schema; \dn schemas; \l databases)
c-sql run app '\d orders'            # columns, types, indexes, keys, references of one table

# 3. query, as a table for reading or as CSV/JSON for using
c-sql run app "select status, count(*) from orders group by status"
c-sql run app --json "select id, total from orders where created_at > now() - interval '1 day'"
c-sql run app --csv -o recent.csv "select * from orders order by id desc limit 1000"

# 4. change data, in a transaction you can check before committing
c-sql run app "begin; update orders set status = 'shipped' where id = 42;"
c-sql run app "select id, status from orders where id = 42"
c-sql run app "commit"               # or rollback

# 5. close when done
c-sql close app
```

`c-sql list` shows the open sessions (name, driver, state, idle time, database, URL without the
password); `c-sql info NAME` one in full.

## Commands

| Command | What it does |
|---|---|
| `c-sql open NAME DSN [--password-env VAR] [--password-stdin] [--user U] [--set N=V] [--pset N=V] [--replace] [--timeout S]` | connect and keep the connection as session NAME (letters, digits, `_ . -`) |
| `c-sql run NAME [SQL...] [options]` | run statements and meta commands; with no SQL (or `-`), from standard input |
| `c-sql list [--json]` | the sessions |
| `c-sql info NAME [--json]` | one session: driver, server version, URL, database, state, times, requests |
| `c-sql cancel NAME` | cancel what runs on the session (from another shell) |
| `c-sql close NAME... \| --all` | disconnect (an open transaction is rolled back) |
| `c-sql drivers [--json]` | the URL schemes this build reaches, with their aliases |
| `c-sql status` | the server: pid, uptime, sessions, memory |
| `c-sql stop` | stop the server, closing every session |

Options of `run`:

| Option | |
|---|---|
| `-f FILE`, `--file FILE` | run a file (repeatable, after the SQL arguments; `-` is stdin) |
| `-F FMT`, `--format FMT` | `aligned` (default: psql's tables), `csv`, `tsv`, `json`, `unaligned`, `vertical`, `wrapped`, `markdown`, `html`, `asciidoc`, `latex`, `troff-ms` |
| `--csv`, `--tsv`, `--json` | short for the format |
| `-t`, `--tuples-only` | rows only: no header, no row count (CSV without its header line) |
| `-x`, `--expanded` | one line per column (wide rows) |
| `--null TEXT` | how NULL is printed (default: nothing) |
| `-o FILE`, `--output FILE` | the results go to FILE (messages and errors still to stderr) |
| `--timeout SECONDS` | cancel the statement after this long; exit status 3 |
| `--on-error-stop` | stop at the first statement that fails (default: go on, like psql) |
| `-1`, `--single-transaction` | the whole script in one transaction, stopping at the first error |
| `-v N=V`, `--set N=V` | a usql variable: `:N` in the SQL (`:'N'` quoted, `:"N"` an identifier) |
| `-P N=V`, `--pset N=V` | any print setting for this run (`\pset` names) |
| `-q`, `--quiet` | no command tags (`INSERT 0 1`, `UPDATE 3`) |

Format options apply to that run only; `\pset` inside the SQL changes the session's settings for
the runs after it, as in psql. Several statements in one `run` are fine (`;` between them); each
prints its result in turn.

## Exit status

| Status | Meaning |
|---|---|
| 0 | everything ran |
| 1 | a statement failed (its error is on stderr: `error: postgres: 42P01: relation "x" does not exist`) |
| 2 | usage: unknown option, bad name, a session of that name is already open |
| 3 | timed out (`--timeout`); the statement was cancelled |
| 4 | no session of that name (never opened, closed, or the server was restarted) |
| 5 | cannot connect (wrong host, port, credentials, database; the network policy) |
| 130 | cancelled (`c-sql cancel`, or Ctrl-C at the `c-sql run`) |
| 70 | the server failed (see `/tmp/c-sql-0/server.log`) |

## Connection strings (DSN)

usql's URLs, `scheme://user@host:port/database?options`. The common ones:

| Database | DSN |
|---|---|
| PostgreSQL | `postgres://user@host:5432/db?sslmode=disable` (`pg:`, `postgresql:`; sslmode `require`, `verify-full`) |
| MySQL / MariaDB | `mysql://user@host:3306/db` (`my:`, `mariadb:`); options `?tls=true`, `?parseTime=true` |
| SQL Server | `sqlserver://user@host:1433?database=db` (`ms:`, `mssql:`; `sqlserver://user@host/INSTANCE`) |
| Oracle | `oracle://user@host:1521/service_name` (`or:`, `ora:`) |
| SQLite | `sqlite3:path/to/file.db` (`sq:`, `file:`); a new file is created; `sqlite3::memory:` |
| ClickHouse | `clickhouse://user@host:9000/db` (`ch:`) |
| Cassandra / ScyllaDB | `cassandra://user@host:9042/keyspace` (`ca:`, `scylla:`) |
| CockroachDB | `cockroachdb://user@host:26257/db` (`cr:`) |
| TiDB, Vitess, SingleStore | `tidb://...`, `vitess://...`, `memsql://...` (the MySQL protocol) |
| Redshift | `redshift://user@host:5439/db` |
| Snowflake | `snowflake://user@account/db/schema?warehouse=W` |
| BigQuery | `bigquery://project/dataset?credentials=...` |
| Trino / Presto | `trino://user@host:8080/catalog/schema`, `presto://...` |
| Spanner | `spanner://projects/P/instances/I/databases/D` |
| Others | Vertica, SAP HANA (`saphana:`), Firebird (`fb:`), Exasol, Databend, Databricks, Athena, DynamoDB, Couchbase, Neo4j, Elasticsearch/OpenSearch (SQL), InfluxDB, QuestDB, Pinot, Druid, rqlite, libSQL/Turso, SurrealDB, ArangoDB, Solr, Hive, Impala, Drill, Avatica/Phoenix, MaxCompute, Tablestore, Cosmos DB, YDB, VoltDB, CrateDB, chai (embedded), csvq (`csvq:dir`: SQL over CSV/TSV/JSON files in a directory) — `c-sql drivers` lists them all |

A name from usql's configuration file (`~/.config/usql/config.yaml`, `connections:`) works as a
DSN. Not in this build: DuckDB and ODBC (they need C libraries usql links with cgo).

**Passwords**: give them with `--password-env VAR` (the variable's value goes from `c-sql` to the
server, never onto a command line or into `c-sql list`), or `--password-stdin`, or usql's
password file (`~/.usqlpass`, `scheme:host:port:db:user:password`). A password in the DSN works
but is visible in the shell's history; `list` and `info` show it as `xxxxx`.

**Reaching the database**: the sandbox's network policy decides which hosts the guest may
connect to; a refused connection is exit status 5 with the policy's error. A database on the
computer that runs the sandbox is `192.0.2.1` (the gateway, which is that computer's
`127.0.0.1`), and only when the sandbox allows it (`allow-loopback`); `127.0.0.1` is the
sandbox itself.

## Meta commands

What usql has, as in psql (run with `c-sql run NAME '\cmd'`; quote them for the shell):

- schema: `\dt [PATTERN]` tables, `\dv` views, `\dm` materialized views, `\ds` sequences, `\di`
  indexes, `\d NAME` one object in full, `\d+` more, `\dn` schemas, `\df` functions, `\l`
  databases, `\du` roles (what the database has; `S` adds system objects: `\dtS`)
- `\conninfo`, `\timing on`, `\x` expanded, `\pset format csv`, `\pset null '(null)'`
- `\set NAME value` and `:NAME` in SQL; `\gset` (store a row's columns in variables); `\gexec`
- `\g FILE` / `\o FILE` (results to a file), `\i FILE` (run a file), `\copy` (between databases:
  `\copy SRC DST 'query' table`), `\c DSN` (another database in the same session)
- `\begin`, `\commit`, `\rollback`; `\watch N` is not useful here (it runs until cancelled)

`\!` (shell), `\e` (editor) and the pager do not work in the sandbox's usql.

## Notes and pitfalls

- **Quoting**: SQL in single shell quotes keeps `$` and `\` as they are: `c-sql run db '\d "Order"'`.
  For SQL with single quotes inside, use double shell quotes, a here-document or a file:

  ```sh
  c-sql run db <<'SQL'
  insert into notes(body) values ('it''s here');
  select count(*) from notes;
  SQL
  ```
- **One request at a time**: the server runs the requests of all sessions in turn. A long query
  on one session makes the others wait. Use `--timeout`, and `c-sql cancel NAME` from another
  shell. While a SQLite statement runs, the server answers nothing else (`c-sql list` waits for
  it); `--timeout`, `c-sql cancel` and Ctrl-C still stop it.
- **Timeouts and cancels**: PostgreSQL (and CockroachDB, Redshift, ...) cancel the statement on
  the server and keep the connection. Other drivers (MySQL's among them) close the connection
  to stop it; the next command reconnects and says `The connection to the server was lost. A
  new connection is open, and the settings of the session are gone.` — a transaction that was
  open is gone then.
- **Transactions** stay open between commands until `commit`/`rollback`; `close` rolls back. An
  error inside a PostgreSQL transaction aborts it (`current transaction is aborted`) until
  `rollback`.
- **Big results**: write them to a file (`-o out.csv --csv`) instead of the terminal; add
  `limit` while exploring.
- **Times**: dates and timestamps print in RFC 3339 (`2024-05-01T00:00:00Z`) by default;
  `--pset time=2006-01-02` (a Go layout) or a name (`RFC3339`, `RFC1123`, `Kitchen`, `Stamp`)
  changes it; `--pset time=2006-01-02` shows dates alone.
- **The server** starts by itself with the first `open` (its first start in a machine takes a
  while: the sandbox compiles it once, then it starts in about a second) and stops 10 minutes
  after its last session closed. It keeps its log in `/tmp/c-sql-0/server.log`. If it was
  stopped or restarted, sessions are gone: open them again.
- Sessions are the sandbox user's; `C_SQL_DIR` picks another server directory (another set of
  sessions). `CSQL_MEMORY_MB` (default 1536) is the most memory the server may use.

## usql directly

```sh
usql 'postgres://alice@db/shop' -c 'select 1'      # one command
usql 'sqlite3:data.db' -f schema.sql               # a script
usql --help                                         # its options
```

At a terminal usql reads the statements you type (without line editing in the sandbox: it
reads lines as the terminal gives them).
