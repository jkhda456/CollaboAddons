#!/usr/bin/env bash
# Checks for the c-sql add-on (out/c-sql.cpio in the packaged runtime, COLLABO_RUNTIME):
#   dbs.py start      PostgreSQL and MariaDB from the distribution's packages, unpacked into
#                     build/testdb and run as this user (skipped where there is no apt)
#   build-host.sh     usql and c-sql for this machine, from the same source (build/host)
#   test_guest.py     the scripts in tests/scripts natively and in the guest, the same output
#                     byte for byte; then the guest's own checks (scripts/guest-extra.sh)
#
#   addons/c-sql/tests/run.sh [--no-db]     (--no-db: SQLite and csvq only)
set -euo pipefail
T="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
[[ "${1:-}" == --no-db ]] || python3 "$T/dbs.py" start || true
python3 "$T/test_guest.py"
