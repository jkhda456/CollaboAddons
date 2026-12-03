# c-sql add-on

`c-sql` and `usql` in the sandbox: SQL databases on the command line, for agents. `c-sql` keeps
database connections open as named **sessions** between commands, as c-sh keeps terminal
sessions: open one once, then run statements and meta commands against it a line (or a script)
at a time, each call a short command that prints its result and exits with a status. Whatever a
connection holds — an open transaction, `SET` values, the search path, temporary tables, usql
variables — carries over until the session is closed.

Underneath is [usql](https://github.com/xo/usql) (the main branch after v0.21.6), built for the
guest with every driver that does not need cgo: PostgreSQL, MySQL/MariaDB, SQL Server, Oracle,
SQLite, ClickHouse, Cassandra/ScyllaDB, CockroachDB, TiDB, Vitess, SingleStore, Redshift,
Snowflake, BigQuery, Spanner, Trino/Presto, Vertica, SAP HANA, Firebird, Exasol, Databend,
Databricks, Athena, DynamoDB, Couchbase, Neo4j, Elasticsearch, OpenSearch, InfluxDB, QuestDB,
Pinot, Druid, rqlite, libSQL, SurrealDB, ArangoDB, Solr, Hive, Impala, Drill, Avatica/Phoenix,
MaxCompute, Tablestore, Cosmos DB, YDB, VoltDB, CrateDB, chai and csvq (`c-sql drivers` lists
their URL schemes) — psql's meta commands (`\dt`, `\d table`, `\l`, `\dn`, `\df`, ...) and its
output formats (aligned tables, CSV, TSV, JSON, vertical, Markdown, HTML, ...).

```
$ PW=... c-sql open shop 'postgres://alice@db.example.com/shop?sslmode=require' --password-env PW
shop: Connected with driver postgres (PostgreSQL 16.4 on x86_64-pc-linux-gnu, ...)
$ c-sql run shop '\dt'
          List of tables
 Schema |   Name   | Type  | Owner
--------+----------+-------+-------
 public | orders   | table | alice
 public | products | table | alice
(2 rows)
$ c-sql run shop --json "select status, count(*) as n from orders group by status"
[{"status":"new","n":12},{"status":"shipped","n":30}]
$ c-sql run shop "begin; update orders set status = 'shipped' where id = 42;"
BEGIN
UPDATE 1
$ c-sql run shop commit
COMMIT
$ c-sql list
NAME  DRIVER    STATE  IDLE  DATABASE  URL
shop  postgres  idle   3s    shop      postgres://alice@db.example.com/shop?sslmode=require
$ c-sql close shop
closed shop
```

| In the guest | What |
|---|---|
| `/usr/bin/c-sql` | the client (C, 60 KB): `open`, `run`, `list`, `info`, `cancel`, `close`, `drivers`, `status`, `stop`, `help` |
| `/usr/bin/usql` | usql (155 MB of wasm): its own command line, and the c-sql server (`usql --c-sql-server SOCKET`, which the client starts) |
| `/usr/share/doc/c-sql/AGENTS.md` | the guide for agents: the loop, every command and option, exit statuses, DSNs, passwords, the network, meta commands, pitfalls |
| `/etc/codex/skills/sql-databases/SKILL.md`, `/root/.agent/skills/sql-databases/SKILL.md`, `/root/.claude/skills/sql-databases/SKILL.md` | the guide as a skill, for Codex, agent and Claude Code |

The image is about 160 MB, so the add-on is not bundled in the runtime (`addons/README.md`); an
app takes `out/c-sql.cpio` and `out/c-sql.json`.

## Turning it on

```json
"addons": {"c-sql": true}
```

or `--addon-dir addons/c-sql/out --addon c-sql` on the engine's command line. It has no settings.
The databases must be reachable under the network policy (`allow`); one on the computer that
runs the sandbox is `192.0.2.1` in the guest, with `allow-loopback`.

## How it works

**Sessions.** The sessions live in one server process, usql started as `usql --c-sql-server
/tmp/c-sql-UID/server.sock` by the first `c-sql open` (`setsid`, its log in
`/tmp/c-sql-UID/server.log`); it stops 10 minutes after its last session closed (`C_SQL_IDLE`)
or at `c-sql stop`. The client sends its command line and working directory over the socket and
writes back what comes: standard output and error, a request for its standard input (SQL from a
pipe or here-document) or for an environment variable (`--password-env`: the password goes from
the client's environment to the server and is put into the connection URL there, never onto a
command line or into `list`), and the exit status. Each session is a usql handler of its own
with its own variables and print settings (usql keeps them in the process; a session swaps
its own in for its request), running each `run` as `usql -c`/`-f` run a script: statements and
meta commands in turn, `\if` blocks, variables, what is left in the query buffer sent at the end.
The requests of all sessions run one at a time. A request has a context of its own: `--timeout`,
`c-sql cancel` and Ctrl-C at the client cancel it; PostgreSQL's driver sends the server a cancel
request then and keeps the connection (patches/usql/0002), others close and reopen it (usql says
so). SQLite runs in the server's own thread, so `c-sql cancel` and Ctrl-C also send the server
SIGUSR1, which SQLite's progress handler answers.

**usql in the guest.** Go has no port to the guest (wasm32 Linux with musl, its programs
WebAssembly modules that import only the kernel's syscall), and usql is Go. So the build takes
three steps:

1. Go 1.27 builds usql for **wasip1** (WebAssembly with WASI preview 1). WASI preview 1 has no
   sockets, and Go's wasip1 port fakes its network in memory; patches/go gives the standard
   library real ones (TCP, UDP for DNS, Unix sockets, with the net poller, deadlines, socket
   options) over imports of a "collabo" host module. Modules that knew no wasip1 get it:
   patches/mod (pebble under chai, go-ora under Oracle, consolesize-go). The drivers that need cgo
   are left out (DuckDB, ODBC, modernc's SQLite); SQLite comes back as go/go-sqlite3, which
   stands in for github.com/mattn/go-sqlite3 and calls the C library through imports.
2. [w2c2](https://github.com/turbolent/w2c2) translates the module to C (195 files, 900 MB);
   tools/godata.py takes Go's data segments out first (100,000 of them, 102 MB) and keeps them as
   one zlib stream (17 MB).
3. The guest's compiler (`userspace/bin/wasm-cc`) compiles that C with runtime/: WASI preview 1
   on Linux (`wasi.c`: the program's file descriptors are the process's own, "/" is preopened,
   standard input and output keep their blocking mode for the shell that started usql), the
   collabo imports (sockets, the terminal's size, the process ID), SQLite 3.54 (`sqlite.c`; built
   as the guest's own, with WAL through python/patches/sqlite-shm.c) and `main.c`, which reserves
   the program's memory in one piece (`CSQL_MEMORY_MB`, default 1536; the guest's `sbrk` grows
   WebAssembly memory, fresh and zeroed, so Go's memory never moves) and inflates the data into
   it before Go's `_start`.

The result is an ordinary guest program. Its first start in a machine takes 15–20 s (the engine
compiles 155 MB of WebAssembly once and keeps it in its program cache); later ones take under a
second, and the server stays up between commands anyway.

## Building

```sh
addons/c-sql/build.sh          # -> out/c-sql.cpio, out/c-sql.json, out/licenses
```

It needs `./build.sh userspace` (wasm-cc, the musl sysroot), clang-19 for w2c2, the usql source
(`USQL_SRC`, default `/mnt/utm/original/usql`) and the network for the first fetch (Go,
w2c2, SQLite, zlib: `sources.lock`) and the Go modules. Most of the time goes to compiling the
C (`JOBS`, default 3; a few files need 2.5 GB of memory each): about 50 minutes on 6 cores, a
third of that with `OPT=-O1`. Disk: about 3 GB while it builds. The stages and their options
are at the top of `build.sh`.

## Checks

```sh
addons/c-sql/tests/run.sh      # [--no-db]: SQLite and csvq only
```

`tests/scripts/{sqlite,csvq,pg,mysql}.sh` run natively (usql built for the host from the same
source, with mattn's cgo SQLite: `tests/build-host.sh`) and in the guest, and must print the same,
byte for byte — every command, its output, its errors and its exit status. PostgreSQL 18 and
MariaDB 11.8 come from the distribution's packages, unpacked and run as the user
(`tests/dbs.py`; skipped without apt). `tests/scripts/guest-extra.sh` checks what only the guest
has: the files, usql itself, the server starting and stopping, SQLite statements stopped by a
timeout, `c-sql cancel` and Ctrl-C with the session still there, settings per session, a wrong
password (exit 5), the password not shown, and a WAL database written by c-sql and Python's
sqlite3 in turn.

All 25 checks pass (the four scripts the same as natively, 423 lines; the guest's part takes
about 30 s, its first compile of usql included).

## Limits

- No DuckDB and no ODBC (C libraries usql links with cgo); MySQL-protocol and most other drivers
  reconnect after a timeout or cancel, losing the session's settings and transaction.
- Requests run one at a time, across sessions.
- usql at a terminal reads plain lines (no line editing, completion or history: the guest's Go
  has no terminal control), and `\!`, `\e` and the pager do not work (no processes from wasip1).
- Oracle's break goes in band (no TCP out-of-band data).

## License

The add-on's own work (build script, patches, runtime, client, server, tests, guide) is
GPL-3.0-only (`../LICENSE`); go/go-sqlite3 and the files added to usql are MIT, as the code they
belong to. What it builds keeps its own license, in `out/licenses`: usql MIT, Go BSD-3-Clause,
w2c2 MIT, SQLite public domain, zlib, and every Go module usql links (`addon-c-sql-go-modules.txt`).
