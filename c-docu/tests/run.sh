#!/usr/bin/env bash
# Checks for the c-docu add-on:
#   test_host.py    docu built natively (build/host): edits are partial (other parts of the package
#                   byte for byte, the edited part changed only where the edit is), the results
#                   open in LibreOffice with the change (when soffice is there), the old binary
#                   formats, new documents, conversions, rendering
#   test_hwp.py     Hangul documents natively: Hangul's own files (tests/samples.lock), edits in
#                   body, cells, headers, notes and form fields, what a .hwp keeps, conversion,
#                   rendering, refusals; pyhwp's reading of the results when hwp5txt is there
#   test_odf.py     OpenDocument files natively (tests/odf, LibreOffice's saves of the fixtures):
#                   edits partial and of every kind, formulas, sheets, slides, conversion to the
#                   Office formats, rendering; LibreOffice's reading of the results when it is there
#   test_text.py    RTF (tests/legacy/report.rtf) edited in place, CSV/TSV as one-sheet workbooks,
#                   Excel's binary workbooks read and converted (calamine's samples), .cell as xlsx
#   test_guest.py   in the guest: what the add-on installs, and tests/edits.sh run in the guest and
#                   natively with the same outputs and files, byte for byte
#
# The guest is the packaged runtime (dist/runtime/collabo-core-<platform>, COLLABO_RUNTIME) with
# out/c-docu.cpio (DOCU_CPIO); DOCU_ENGINE and DOCU_KERNEL pick another engine binary or kernel,
# DOCU_HOST another native docu, DOCU_SOFFICE LibreOffice.
#
#   addons/c-docu/tests/run.sh [--host]     (--host: only the native checks)
set -euo pipefail
T="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
status=0
python3 "$T/test_host.py" || status=1
python3 "$T/test_hwp.py" || status=1
python3 "$T/test_odf.py" || status=1
python3 "$T/test_text.py" || status=1
[[ "${1:-}" == --host ]] || python3 "$T/test_guest.py" || status=1
exit $status
