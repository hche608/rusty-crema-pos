#!/usr/bin/env bash
set -euo pipefail

MAX_FILE_LINES=200
MAX_FN_LINES=45
VIOLATIONS=0

# Scan hand-written Rust files in src/ and tests/ (excluding generated entities & migrations)
while IFS= read -r -d '' file; do
  line_count=$(wc -l < "$file" | tr -d ' ')
  if [ "$line_count" -gt "$MAX_FILE_LINES" ]; then
    echo "STRUCTURE VIOLATION [FILE_LENGTH]: $file has $line_count lines (max $MAX_FILE_LINES)"
    VIOLATIONS=$((VIOLATIONS + 1))
  fi

  # Check individual function lengths via brace-depth tracking
  fn_violations=$(awk -v max_fn="$MAX_FN_LINES" -v fname="$file" '
    /^[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?(async[[:space:]]+)?fn[[:space:]]+[a-zA-Z0-9_]+/ {
      if (!in_fn) {
        in_fn = 1
        fn_start = NR
        fn_sig = $0
        gsub(/^[[:space:]]+/, "", fn_sig)
        depth = 0
        opened = 0
      }
    }
    in_fn {
      line = $0
      opens = gsub(/\{/, "{", line)
      closes = gsub(/\}/, "}", line)
      if (opens > 0) opened = 1
      depth += opens - closes
      if (opened && depth <= 0) {
        fn_len = NR - fn_start + 1
        if (fn_len > max_fn) {
          printf "STRUCTURE VIOLATION [FN_LENGTH]: %s:%d (%d lines > %d): %s\n", fname, fn_start, fn_len, max_fn, fn_sig
          bad++
        }
        in_fn = 0
      }
    }
    END { exit (bad > 0 ? 1 : 0) }
  ' "$file" || true)

  if [ -n "$fn_violations" ]; then
    echo "$fn_violations"
    VIOLATIONS=$((VIOLATIONS + 1))
  fi
done < <(find src tests -type f -name '*.rs' \
  ! -path 'src/entities/*' \
  ! -path 'src/migrations/*' \
  -print0)

if [ "$VIOLATIONS" -gt 0 ]; then
  echo "FAILED: $VIOLATIONS code structure violation(s) detected."
  exit 1
fi

echo "OK: All hand-written Rust files comply with <=${MAX_FILE_LINES} file lines and <=${MAX_FN_LINES} function lines."
