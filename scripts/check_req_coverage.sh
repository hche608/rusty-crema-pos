#!/usr/bin/env bash
set -euo pipefail

REQUIRED_REQS=(
  "REQ-POS-01" "REQ-POS-02" "REQ-POS-03" "REQ-POS-04" "REQ-POS-05" "REQ-POS-06" "REQ-POS-07"
  "REQ-KDS-01" "REQ-KDS-02" "REQ-KDS-03" "REQ-KDS-04" "REQ-KDS-05" "REQ-KDS-06"
  "REQ-SYS-01" "REQ-SYS-02" "REQ-SYS-03" "REQ-SYS-04" "REQ-SYS-05" "REQ-SYS-06"
  "REQ-SEC-01" "REQ-SEC-02" "REQ-SEC-03" "REQ-SEC-04"
  "REQ-OPS-01" "REQ-OPS-02" "REQ-OPS-03" "REQ-OPS-04" "REQ-OPS-05"
  "REQ-ADM-01" "REQ-ADM-02" "REQ-ADM-03"
  "REQ-RPT-01" "REQ-RPT-02" "REQ-RPT-03"
  "REQ-SIM-01" "REQ-SIM-02" "REQ-SIM-03"
)

MISSING=0
for req in "${REQUIRED_REQS[@]}"; do
  if ! grep -rn --include="*.rs" "$req" tests/ >/dev/null 2>&1; then
    echo "MISSING REQUIREMENT TEST: $req"
    MISSING=$((MISSING + 1))
  fi
done

if [ "$MISSING" -gt 0 ]; then
  echo "FAILED: $MISSING requirement(s) lack corresponding test coverage in tests/."
  exit 1
fi

echo "OK: All ${#REQUIRED_REQS[@]} requirements are mapped in tests/."
