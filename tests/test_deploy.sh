#!/bin/bash
# Tests for deploy.sh argument parsing, pubnet safety checks, and helpers.
set -euo pipefail

TESTS_RUN=0
TESTS_PASSED=0
TESTS_FAILED=0

pass() {
  TESTS_RUN=$((TESTS_RUN + 1))
  TESTS_PASSED=$((TESTS_PASSED + 1))
  echo "  ✓ $1"
}

fail() {
  TESTS_RUN=$((TESTS_RUN + 1))
  TESTS_FAILED=$((TESTS_FAILED + 1))
  echo "  ✗ $1"
  [ -n "${2:-}" ] && echo "    expected: $2" && echo "    got:      $3"
}

assert_eq() {
  local expected="$1" actual="$2" msg="$3"
  if [ "$expected" = "$actual" ]; then pass "$msg"; else fail "$msg" "$expected" "$actual"; fi
}

assert_exit_nonzero() {
  local msg="$1"; shift
  if "$@" >/dev/null 2>&1; then fail "$msg" "non-zero exit" "exit 0"; else pass "$msg"; fi
}

assert_exit_zero() {
  local msg="$1"; shift
  if "$@" >/dev/null 2>&1; then pass "$msg"; else fail "$msg" "exit 0" "non-zero exit"; fi
}

assert_output_contains() {
  local needle="$1" msg="$2"; shift 2
  local output
  if output=$("$@" 2>&1); then
    fail "$msg" "non-zero exit containing '$needle'" "exit 0"
  elif [[ "$output" == *"$needle"* ]]; then
    pass "$msg"
  else
    fail "$msg" "output containing '$needle'" "$output"
  fi
}

setup() {
  MOCK_TMPDIR=$(mktemp -d)
  MOCK_GIT_DIR="$MOCK_TMPDIR/bin"
  mkdir -p "$MOCK_GIT_DIR"
  mkdir -p "$MOCK_TMPDIR/deployments"
  OUT_DIR="$MOCK_TMPDIR/deployments"

  _write_clean_main_git

  cat > "$MOCK_GIT_DIR/stellar" <<'STELLARMOCK'
#!/bin/bash
exit 0
STELLARMOCK
  chmod +x "$MOCK_GIT_DIR/stellar"

  cat > "$MOCK_GIT_DIR/curl" <<'CURLMOCK'
#!/bin/bash
exit 0
CURLMOCK
  chmod +x "$MOCK_GIT_DIR/curl"

  export PATH="$MOCK_GIT_DIR:$PATH"

  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." && pwd)"
  SCRIPT="$SCRIPT_DIR/deploy.sh"

  eval "$(sed -n '/^sha256_of()/,/^# ----/p' "$SCRIPT" | head -n -1)"
  eval "$(sed -n '/^is_checksum_valid_contract_id()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^apply_token_default()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^read_contract_version()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^verify_contract_version()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^validate_pubnet_config()/,/^}/p' "$SCRIPT")"
  TESTNET_NATIVE_TOKEN=$(sed -n 's/^TESTNET_NATIVE_TOKEN="\(.*\)"$/\1/p' "$SCRIPT")
  export TESTNET_NATIVE_TOKEN
  export -f apply_token_default read_contract_version verify_contract_version
  eval "$(sed -n '/^probe_pubnet_network()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^validate_pubnet_network()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^validate_pubnet_artifacts()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^compute_artifact_hashes()/,/^}/p' "$SCRIPT")"
  eval "$(sed -n '/^parse_args()/,/^# ----/p' "$SCRIPT" | head -n -1)"
  eval "$(sed -n '/^validate_pubnet()/,/^# ----/p' "$SCRIPT" | head -n -1)"
  export -f sha256_of is_checksum_valid_contract_id validate_pubnet_config probe_pubnet_network validate_pubnet_network validate_pubnet_artifacts compute_artifact_hashes parse_args validate_pubnet

  NETWORK="testnet"
  IDENTITY="deployer"
  REFUND_WINDOW_LEDGERS="17280"
  TOKEN=$(python3 - <<'PY'
import sys
alphabet="ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
body=bytes([16])+bytes(range(32))
crc=0
for byte in body:
    crc ^= byte << 8
    for _ in range(8):
        if crc & 0x8000:
            crc=((crc << 1)^0x1021)&0xffff
        else:
            crc=(crc << 1)&0xffff
raw=body+crc.to_bytes(2,"little")
bits=int.from_bytes(raw,"big")
print("".join(alphabet[(bits>>(5*(55-index)))&31] for index in range(56)))
PY
)

  ANCHOR_WASM="$MOCK_TMPDIR/receipt_anchor.wasm"
  VAULT_WASM="$MOCK_TMPDIR/refund_vault.wasm"
  printf "anchor" > "$ANCHOR_WASM"
  printf "vault" > "$VAULT_WASM"
  ANCHOR_HASH=$(printf "%.064d" 0)
  VAULT_HASH=$(printf "%.064d" 0)

  cat > "$OUT_DIR/pubnet.env" <<'ENV'
NEXT_PUBLIC_RECEIPT_ANCHOR_ID=CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
NEXT_PUBLIC_REFUND_VAULT_ID=CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
MERCHANT_ADDRESS=GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
TOKEN_ADDRESS=CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
REFUND_WINDOW_LEDGERS=17280
RECEIPT_ANCHOR_VERSION=0.3.0
RECEIPT_ANCHOR_WASM_HASH=0000000000000000000000000000000000000000000000000000000000000000
REFUND_VAULT_VERSION=0.3.0
REFUND_VAULT_WASM_HASH=0000000000000000000000000000000000000000000000000000000000000000
ENV
}

_write_clean_main_git() {
  cat > "$MOCK_GIT_DIR/git" <<'GITMOCK'
#!/bin/bash
case "$1" in
  diff)
    exit 0
    ;;
  rev-parse)
    case "${2:-}" in
      --abbrev-ref) echo "main" ;;
      HEAD) echo "abc123def456789012345678901234567890abcd" ;;
      *) exit 1 ;;
    esac
    ;;
  *) exit 1 ;;
esac
GITMOCK
  chmod +x "$MOCK_GIT_DIR/git"
}

_write_dirty_git() {
  cat > "$MOCK_GIT_DIR/git" <<'GITMOCK'
#!/bin/bash
case "$1" in
  diff)
    if [ "${2:-}" = "--cached" ]; then exit 0; fi
    exit 1
    ;;
  rev-parse)
    case "${2:-}" in
      --abbrev-ref) echo "main" ;;
      HEAD) echo "abc123" ;;
      *) exit 1 ;;
    esac
    ;;
  *) exit 1 ;;
esac
GITMOCK
  chmod +x "$MOCK_GIT_DIR/git"
}

_write_wrong_branch_git() {
  cat > "$MOCK_GIT_DIR/git" <<'GITMOCK'
#!/bin/bash
case "$1" in
  diff) exit 0 ;;
  rev-parse)
    case "${2:-}" in
      --abbrev-ref) echo "feature/my-branch" ;;
      HEAD) echo "abc123" ;;
      *) exit 1 ;;
    esac
    ;;
  *) exit 1 ;;
esac
GITMOCK
  chmod +x "$MOCK_GIT_DIR/git"
}

_write_no_head_git() {
  cat > "$MOCK_GIT_DIR/git" <<'GITMOCK'
#!/bin/bash
case "$1" in
  diff) exit 0 ;;
  rev-parse)
    case "${2:-}" in
      --abbrev-ref) echo "main" ;;
      HEAD) exit 1 ;;
      *) exit 1 ;;
    esac
    ;;
  *) exit 1 ;;
esac
GITMOCK
  chmod +x "$MOCK_GIT_DIR/git"
}

_write_unreachable_pubnet() {
  cat > "$MOCK_GIT_DIR/curl" <<'CURLMOCK'
#!/bin/bash
exit 1
CURLMOCK
  chmod +x "$MOCK_GIT_DIR/curl"
}

cleanup() { rm -rf "$MOCK_TMPDIR"; }
trap cleanup EXIT

echo ""
echo "==========================================================="
echo "deploy.sh test suite"
echo "==========================================================="
echo ""

setup

echo "--- parse_args: --network flag ---"
NETWORK="testnet"; parse_args --network pubnet
assert_eq "pubnet" "$NETWORK" "--network pubnet sets NETWORK"
NETWORK="testnet"; parse_args --network testnet
assert_eq "testnet" "$NETWORK" "--network testnet sets NETWORK"
NETWORK="testnet"; parse_args --network futurenet
assert_eq "futurenet" "$NETWORK" "--network futurenet sets NETWORK"

setup
NETWORK="testnet"; parse_args
assert_eq "testnet" "$NETWORK" "no flag preserves default testnet"

setup
assert_exit_zero "valid --network testnet succeeds in subshell" bash -c 'NETWORK=testnet; parse_args --network testnet'
setup
assert_output_contains "Error: unknown argument '--invalid'" "unknown argument produces error" bash -c 'NETWORK=testnet; parse_args --invalid'
setup
assert_output_contains "Error: --network requires a value" "--network without value produces error" bash -c 'NETWORK=testnet; parse_args --network'

echo ""
echo "--- validate_pubnet: happy path ---"
setup
NETWORK="pubnet"
assert_exit_zero "clean tree + main branch + valid pubnet config passes" validate_pubnet

setup
_write_dirty_git
NETWORK="pubnet"
assert_output_contains "Working tree has uncommitted changes" "dirty working tree rejected" bash -c 'NETWORK=pubnet TOKEN="$1" REFUND_WINDOW_LEDGERS="$2" OUT_DIR="$3" validate_pubnet' _ "$TOKEN" "$REFUND_WINDOW_LEDGERS" "$OUT_DIR"

setup
_write_wrong_branch_git
NETWORK="pubnet"
assert_output_contains "Current branch is 'feature/my-branch', not 'main'" "non-main branch rejected" bash -c 'NETWORK=pubnet TOKEN="$1" REFUND_WINDOW_LEDGERS="$2" OUT_DIR="$3" validate_pubnet' _ "$TOKEN" "$REFUND_WINDOW_LEDGERS" "$OUT_DIR"

setup
_write_no_head_git
NETWORK="pubnet"
assert_output_contains "Cannot determine commit SHA" "cannot determine commit SHA rejected" bash -c 'NETWORK=pubnet TOKEN="$1" REFUND_WINDOW_LEDGERS="$2" OUT_DIR="$3" validate_pubnet' _ "$TOKEN" "$REFUND_WINDOW_LEDGERS" "$OUT_DIR"

echo ""
echo "--- pubnet placeholders ---"
setup
sed -i 's/^TOKEN_ADDRESS=.*/TOKEN_ADDRESS=<pending-deployment>/' "$OUT_DIR/pubnet.env"
NETWORK="pubnet"
assert_output_contains "TOKEN_ADDRESS is still <pending-deployment>" "placeholder key named in failure" bash -c 'NETWORK=pubnet OUT_DIR="$1" validate_pubnet' _ "$OUT_DIR"

echo ""
echo "--- pubnet token validation ---"
setup
TOKEN="not-a-contract"
NETWORK="pubnet"
assert_output_contains "TOKEN is not a checksum-valid" "malformed token rejected" bash -c 'NETWORK=pubnet TOKEN="$1" OUT_DIR="$2" validate_pubnet' _ "$TOKEN" "$OUT_DIR"

setup
TOKEN="${TOKEN%?}X"
NETWORK="pubnet"
assert_output_contains "TOKEN is not a checksum-valid" "checksum-invalid token rejected" bash -c 'NETWORK=pubnet TOKEN="$1" OUT_DIR="$2" validate_pubnet' _ "$TOKEN" "$OUT_DIR"

setup
TOKEN="CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC"
NETWORK="pubnet"
assert_output_contains "testnet token contract" "testnet token rejected" bash -c 'NETWORK=pubnet TOKEN="$1" OUT_DIR="$2" validate_pubnet' _ "$TOKEN" "$OUT_DIR"

echo ""
echo "--- pubnet refund window validation ---"
for window in 0 -1 abc; do
  setup
  REFUND_WINDOW_LEDGERS="$window"
  assert_output_contains "REFUND_WINDOW_LEDGERS must be a positive integer" "invalid refund window $window rejected" bash -c 'NETWORK=pubnet REFUND_WINDOW_LEDGERS="$1" OUT_DIR="$2" validate_pubnet' _ "$window" "$OUT_DIR"
done

echo ""
echo "--- pubnet network reachability ---"
setup
_write_unreachable_pubnet
NETWORK="pubnet"
assert_output_contains "Pubnet network is unreachable" "unreachable pubnet rejected" bash -c 'NETWORK=pubnet OUT_DIR="$1" validate_pubnet' _ "$OUT_DIR"

echo ""
echo "--- pubnet artifacts ---"
setup
rm -f "$ANCHOR_WASM"
assert_output_contains "Missing WASM artifact" "missing artifact rejected" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" ANCHOR_HASH="$3" VAULT_HASH="$4" validate_pubnet_artifacts' _ "$ANCHOR_WASM" "$VAULT_WASM" "$ANCHOR_HASH" "$VAULT_HASH"

setup
ANCHOR_HASH="unknown"
assert_output_contains "artifact hash is unknown or invalid" "unknown anchor hash rejected" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" ANCHOR_HASH="$3" VAULT_HASH="$4" validate_pubnet_artifacts' _ "$ANCHOR_WASM" "$VAULT_WASM" "$ANCHOR_HASH" "$VAULT_HASH"

setup
VAULT_HASH="unknown"
assert_output_contains "artifact hash is unknown or invalid" "unknown vault hash rejected" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" ANCHOR_HASH="$3" VAULT_HASH="$4" validate_pubnet_artifacts' _ "$ANCHOR_WASM" "$VAULT_WASM" "$ANCHOR_HASH" "$VAULT_HASH"

echo ""
echo "--- token default (#1137) ---"
for net in testnet futurenet; do
  NETWORK="$net"; TOKEN=""; apply_token_default
  assert_eq "$TESTNET_NATIVE_TOKEN" "$TOKEN" "$net falls back to the native asset"
done
NETWORK="pubnet"; TOKEN=""; apply_token_default
assert_eq "" "$TOKEN" "pubnet gets no default token"
NETWORK="testnet"; TOKEN="CCHOSEN"; apply_token_default
assert_eq "CCHOSEN" "$TOKEN" "an explicit TOKEN is kept"
assert_output_contains "Set TOKEN=" "unknown network without TOKEN is refused" bash -c 'NETWORK=other TOKEN= apply_token_default'

setup
assert_output_contains "set TOKEN=<pubnet asset contract id>" "pubnet without TOKEN stops at the pre-flight" bash -c 'NETWORK=pubnet TOKEN= OUT_DIR="$1" validate_pubnet' _ "$OUT_DIR"

echo ""
echo "--- deployed version check (#1138) ---"
# The CLI prints a returned string JSON-encoded, so the mock does too.
setup
cat > "$MOCK_GIT_DIR/stellar" <<'STELLARMOCK'
#!/bin/bash
[[ "$*" == *"-- get_version"* ]] || exit 1
echo '"0.3.0"'
STELLARMOCK
NETWORK="pubnet"; IDENTITY="deployer"
assert_eq "0.3.0" "$(read_contract_version CID)" "quotes are stripped from the reported version"
assert_exit_zero "matching version passes" verify_contract_version ReceiptAnchor CID 0.3.0
assert_output_contains "Version mismatch" "different version fails" verify_contract_version ReceiptAnchor CID 0.4.0

cat > "$MOCK_GIT_DIR/stellar" <<'STELLARMOCK'
#!/bin/bash
exit 1
STELLARMOCK
assert_output_contains "got UNKNOWN" "a failed call is reported, not passed" verify_contract_version RefundVault CID 0.3.0
echo "--- artifacts required before any deploy ---"
setup
eval "$(sed -n '/^require_artifacts()/,/^}/p' "$SCRIPT")"
export -f require_artifacts
assert_exit_zero "all artifacts present passes" require_artifacts "$ANCHOR_WASM" "$VAULT_WASM"
assert_output_contains "receipt_shard.wasm" "missing shard artifact rejected" bash -c 'require_artifacts "$1" "$2"' _ "$ANCHOR_WASM" "$MOCK_TMPDIR/receipt_shard.wasm"

echo ""
echo "--- sha256_of: hash computation ---"
setup
TEST_FILE="$MOCK_TMPDIR/testfile.txt"
echo "hello world" > "$TEST_FILE"
HASH=$(sha256_of "$TEST_FILE")
EXPECTED="a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447"
assert_eq "$EXPECTED" "$HASH" "sha256_of computes correct hash"
# Without a hash tool there is no digest, so sha256_of prints nothing and
# fails; it used to print the placeholder "unknown", which the deploy flow
# then recorded as if it were a hash (#1174).
if HASH_ALT=$(PATH=/nonexistent sha256_of "$TEST_FILE" 2>/dev/null); then STATUS=0; else STATUS=$?; fi
assert_eq "" "$HASH_ALT" "sha256_of prints no hash without a sha256 tool"
assert_eq "1" "$STATUS" "sha256_of fails without a sha256 tool"
if HASH_ALT=$(sha256_of "$MOCK_TMPDIR/does-not-exist.wasm" 2>/dev/null); then STATUS=0; else STATUS=$?; fi
assert_eq "" "$HASH_ALT" "sha256_of prints no hash for a missing file"
assert_eq "1" "$STATUS" "sha256_of fails for a missing file"

echo ""
echo "--- compute_artifact_hashes: a missing hash never reaches deploy ---"
setup
assert_exit_zero "both artifact hashes are computed" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" compute_artifact_hashes' _ "$ANCHOR_WASM" "$VAULT_WASM"
assert_output_contains "cannot compute the SHA-256" "no hash tool stops the deploy before upload" bash -c 'PATH=/nonexistent; ANCHOR_WASM="$1" VAULT_WASM="$2" compute_artifact_hashes' _ "$ANCHOR_WASM" "$VAULT_WASM"
rm -f "$VAULT_WASM"
assert_output_contains "cannot compute the SHA-256 of $VAULT_WASM" "missing vault artifact stops the deploy" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" compute_artifact_hashes' _ "$ANCHOR_WASM" "$VAULT_WASM"

setup
ANCHOR_HASH=""
assert_output_contains "artifact hash is unknown or invalid" "empty anchor hash rejected" bash -c 'ANCHOR_WASM="$1" VAULT_WASM="$2" ANCHOR_HASH="$3" VAULT_HASH="$4" validate_pubnet_artifacts' _ "$ANCHOR_WASM" "$VAULT_WASM" "$ANCHOR_HASH" "$VAULT_HASH"

echo ""
echo "--- deploy.sh: hashing runs before any deploy command ---"
HASH_LINE=$(grep -n '^if ! compute_artifact_hashes; then' "$SCRIPT" | cut -d: -f1)
DEPLOY_LINE=$(grep -n 'stellar contract deploy' "$SCRIPT" | head -n 1 | cut -d: -f1)
if [ -n "$HASH_LINE" ] && [ -n "$DEPLOY_LINE" ] && [ "$HASH_LINE" -lt "$DEPLOY_LINE" ]; then
  pass "compute_artifact_hashes gates the script before the first stellar contract deploy"
else
  fail "compute_artifact_hashes gates the script before the first stellar contract deploy" "hash check (line ${HASH_LINE:-none}) before deploy (line ${DEPLOY_LINE:-none})" "not in that order"
fi

echo ""
echo "==========================================================="
echo "Results: $TESTS_PASSED passed, $TESTS_FAILED failed, $TESTS_RUN total"
echo "==========================================================="

if [ "$TESTS_FAILED" -gt 0 ]; then exit 1; fi
exit 0
