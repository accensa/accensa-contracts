#!/usr/bin/env bash
# Regression test for issue #1049: treasury and cross_chain must be covered by
# the WASM size budget gate (both the script's CONTRACTS list and the JSON
# budget file).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
GATE="$REPO_ROOT/scripts/check_wasm_budget.sh"
BUDGET_FILE="$REPO_ROOT/.wasm-budget.json"

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

for contract in treasury cross_chain; do
  if ! grep -q "\"$contract\"" "$GATE"; then
    fail "$contract is missing from CONTRACTS in scripts/check_wasm_budget.sh"
  fi

  if command -v jq >/dev/null 2>&1; then
    budget=$(jq -r --arg key "$contract" '.[$key] // empty' "$BUDGET_FILE")
  else
    budget=$(python3 - "$BUDGET_FILE" "$contract" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    data = json.load(f)
print(data.get(sys.argv[2], ""))
PY
)
  fi

  if ! [[ "$budget" =~ ^[0-9]+$ ]]; then
    fail "$contract has no numeric budget entry in .wasm-budget.json"
  fi
  if [ "$budget" -le 0 ] || [ "$budget" -gt 130971 ]; then
    fail "$contract budget ($budget) must be within the deployable wasm limit (130971)"
  fi
done

echo "OK: treasury and cross_chain are covered by the WASM budget gate."
