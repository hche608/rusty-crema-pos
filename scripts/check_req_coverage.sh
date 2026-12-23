#!/usr/bin/env bash
set -euo pipefail

# Enforce 100% traceability coverage across all canonical REQ-* identifiers in tests/
REQUIRED_REQS=(
  REQ-STR-01 REQ-STR-02 REQ-STR-03 REQ-STR-04
  REQ-ADM-01 REQ-ADM-02 REQ-ADM-03 REQ-ADM-04
  REQ-POS-01 REQ-POS-02 REQ-POS-03 REQ-POS-04 REQ-POS-05 REQ-POS-06 REQ-POS-07 REQ-POS-08 REQ-POS-09 REQ-POS-10 REQ-POS-11
  REQ-KDS-01 REQ-KDS-02 REQ-KDS-03 REQ-KDS-04 REQ-KDS-05
  REQ-RPT-01 REQ-RPT-02 REQ-RPT-03 REQ-RPT-04
  REQ-OPS-01 REQ-OPS-02 REQ-OPS-03 REQ-OPS-04
  REQ-SEC-01 REQ-SEC-02 REQ-SEC-03 REQ-SEC-04
  REQ-SYS-01 REQ-SYS-02 REQ-SYS-03 REQ-SYS-04 REQ-SYS-05 REQ-SYS-06
  REQ-SIM-01 REQ-SIM-02 REQ-SIM-03
)

COVERED_REQS=$(grep -RhoE 'REQ-[A-Z]+-[0-9]+' tests/ | sort -u)

MISSING=()
for req in "${REQUIRED_REQS[@]}"; do
  if ! grep -Fxq "$req" <<< "$COVERED_REQS"; then
    MISSING+=("$req")
  fi
done

if [ "${#MISSING[@]}" -gt 0 ]; then
  echo "FAIL: Missing REQ-* test traceability markers in tests/:"
  printf '  - %s\n' "${MISSING[@]}"
  exit 1
fi

echo "PASS: All ${#REQUIRED_REQS[@]} canonical REQ-* requirements are covered in tests/."
