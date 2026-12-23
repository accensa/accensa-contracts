#!/usr/bin/env bash
# Tests for deploy.sh post-deployment version verification (#1043).
#
# Proves, without a network, that:
#   * the post-deploy version check is invoked for BOTH testnet and pubnet,
#   * it is skipped for networks that are not verification targets (futurenet),
#   * a version mismatch is reported and fails (non-zero), so a stale-bytecode
#     deploy cannot pass silently, and a matching version passes.
#
# The guard predicate `should_verify_network` and the comparison helpers
# `read_contract_version` / `verify_contract_version` are sourced straight out
# of deploy.sh, so this is a regression guard on the real code. A stub `stellar`
# on PATH stands in for the network. DEPLOY_SCRIPT=<path> checks another copy.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEPLOY_SCRIPT="${DEPLOY_SCRIPT:-$REPO_ROOT/deploy.sh}"

TESTS_PASSED=0
pass() { echo "  [ok] $1"; TESTS_PASSED=$((TESTS_PASSED + 1)); }
fail() {
  echo "  [X] $1" >&2
  [ $# -gt 1 ] && echo "      expected: $2" >&2
  [ $# -gt 2 ] && echo "      actual:   $3" >&2
  exit 1
}
assert_eq() {
  local expected="$1" actual="$2" msg="$3"
  if [ "$expected" = "$actual" ]; then pass "$msg"; else fail "$msg" "$expected" "$actual"; fi
}
assert_exit_zero() {
  local msg="$1"; shift
  if "$@" >/dev/null 2>&1; then pass "$msg"; else fail "$msg" "exit 0" "non-zero exit"; fi
}
assert_exit_nonzero() {
  local msg="$1"; shift
  if "$@" >/dev/null 2>&1; then fail "$msg" "non-zero exit" "exit 0"; else pass "$msg"; fi
}

eval "$(sed -n '/^should_verify_network()/,/^}/p' "$DEPLOY_SCRIPT")"
eval "$(sed -n '/^read_contract_version()/,/^}/p' "$DEPLOY_SCRIPT")"
eval "$(sed -n '/^verify_contract_version()/,/^}/p' "$DEPLOY_SCRIPT")"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

echo "deploy.sh network-verification test suite"

# --- the guard runs for both testnet and pubnet, not futurenet ---
assert_exit_zero    "version check runs for testnet (#1043)"  should_verify_network testnet
assert_exit_zero    "version check runs for pubnet"           should_verify_network pubnet
assert_exit_nonzero "version check is skipped for futurenet"  should_verify_network futurenet

# --- the check actually compares versions, on whichever network ---
# Stub `stellar` so `-- get_version` returns a JSON-quoted "0.3.0".
mkdir -p "$work/bin"
cat > "$work/bin/stellar" <<'MOCK'
#!/usr/bin/env bash
case "$*" in
  *" -- get_version"*|*" get_version"*) echo '"0.3.0"' ;;
  *) exit 1 ;;
esac
MOCK
chmod +x "$work/bin/stellar"
export PATH="$work/bin:$PATH"

for net in testnet pubnet; do
  NETWORK="$net" IDENTITY="deployer"
  export NETWORK IDENTITY
  assert_eq "0.3.0" "$(read_contract_version CID)" \
    "[$net] quotes are stripped from the reported version"
  assert_exit_zero "[$net] a matching version passes" \
    verify_contract_version ReceiptAnchor CID 0.3.0
  assert_exit_nonzero "[$net] a mismatched version fails (stale bytecode caught)" \
    verify_contract_version ReceiptAnchor CID 0.4.0
done

echo ""
echo "All $TESTS_PASSED network-verification checks passed."
