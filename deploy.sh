#!/bin/bash
# Deploys the Accensa contracts to a Stellar network and records the resulting
# contract IDs to deployments/<network>.env, so every deployment leaves a
# committed, independently verifiable trail instead of scrolling past in stdout.
set -euo pipefail

# ---------------------------------------------------------------------------
# Defaults
# ---------------------------------------------------------------------------
NETWORK="${NETWORK:-testnet}"
IDENTITY="${IDENTITY:-deployer}"
# Settlement token. Set TOKEN=... to choose one. Testnet and futurenet fall back
# to the native XLM SAC (see apply_token_default); pubnet has no default, so a
# mainnet vault can never be initialized with a test asset by omission.
TOKEN="${TOKEN:-}"
TESTNET_NATIVE_TOKEN="CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC"
# 17280 ledgers is approximately 1 day at ~5s per ledger.
REFUND_WINDOW_LEDGERS="${REFUND_WINDOW_LEDGERS:-17280}"

OUT_DIR="deployments"

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

# Abort the deploy if no SHA-256 tool is available at all. Called once before
# the build so a run can never reach the point where artifact hashes are
# recorded (and, on pubnet, shown for operator approval) with the "unknown"
# placeholder standing in for a real digest (#1133). We do not silently fall
# back to a different hash algorithm: the recorded digest must be SHA-256.
require_hash_tool() {
  if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    echo "❌ FAIL: cannot compute artifact SHA-256 — neither 'sha256sum' nor 'shasum' is on PATH." >&2
    echo "        Install GNU coreutils (provides sha256sum) or Perl's shasum, then re-run." >&2
    exit 1
  fi
}

# Compute SHA-256 of a file in a portable way (Linux sha256sum / macOS shasum).
# Prints the 64-character hex digest and nothing else. When there is no file,
# no hash tool, or the tool's output is not a digest, it prints nothing, says
# why on stderr and returns 1: there is no placeholder value a caller could
# mistake for a hash. What a missing hash means is the caller's decision.
sha256_of() {
  local file="$1" digest
  if [ ! -f "$file" ]; then
    echo "sha256_of: no such file: $file" >&2
    return 1
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    digest=$(sha256sum "$file") || return 1
  elif command -v shasum >/dev/null 2>&1; then
    digest=$(shasum -a 256 "$file") || return 1
  else
    echo "sha256_of: neither sha256sum nor shasum is on PATH" >&2
    return 1
  fi
  digest="${digest%% *}"
  if [[ ! "$digest" =~ ^[0-9a-f]{64}$ ]]; then
    echo "sha256_of: unexpected output from the hash tool for $file" >&2
    return 1
  fi
  printf '%s\n' "$digest"
}

is_checksum_valid_contract_id() {
  python3 - "$1" <<'PY'
import sys

text = sys.argv[1]
alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
if len(text) != 56 or text[0] != "C":
    raise SystemExit(1)

try:
    values = [alphabet.index(char) for char in text]
except ValueError:
    raise SystemExit(1)

bits = 0
width = 0
raw = bytearray()
for value in values:
    bits = (bits << 5) | value
    width += 5
    while width >= 8:
        width -= 8
        raw.append((bits >> width) & 0xff)

if len(raw) != 35:
    raise SystemExit(1)

body = bytes(raw[:33])
checksum = bytes(raw[33:35])
crc = 0
for byte in body:
    crc ^= byte << 8
    for _ in range(8):
        if crc & 0x8000:
            crc = ((crc << 1) ^ 0x1021) & 0xffff
        else:
            crc = (crc << 1) & 0xffff

if body[0] != 16:
    raise SystemExit(1)
if int.from_bytes(checksum, "little") != crc:
    raise SystemExit(1)
PY
}

# Fill in the default token for the test networks only. Must run after
# parse_args, because --network can change NETWORK. Pubnet is left empty here so
# the pre-flight reports it alongside every other problem.
apply_token_default() {
  [ -n "$TOKEN" ] && return 0
  case "$NETWORK" in
    testnet | futurenet) TOKEN="$TESTNET_NATIVE_TOKEN" ;;
    pubnet) ;;
    *)
      echo "Error: no default token for network '$NETWORK'. Set TOKEN=<asset contract id>." >&2
      return 1
      ;;
  esac
}

# Print the version a deployed contract reports. The CLI prints a returned
# string JSON-encoded ("0.3.0"), so the quotes are removed before comparing.
read_contract_version() {
  local out
  out=$(stellar contract invoke --id "$1" --network "$NETWORK" \
    --source "$IDENTITY" -- get_version 2>/dev/null) || {
    echo "UNKNOWN"
    return 0
  }
  printf '%s\n' "$out" | tail -n 1 | tr -d '"\r'
}

# Compare a deployed contract's version with the source version it was built from.
verify_contract_version() {
  local name="$1" id="$2" expected="$3" actual
  actual=$(read_contract_version "$id")
  echo "   $name version: $actual"
  if [ "$actual" != "$expected" ]; then
    echo "   ⚠️  Version mismatch! Expected $expected, got $actual" >&2
    return 1
  fi
}

validate_pubnet_config() {
  local config_file="$OUT_DIR/pubnet.env"
  local errors=0

  if [ -f "$config_file" ]; then
    while IFS='=' read -r key value; do
      if [[ "$value" == *"<pending-deployment>"* ]]; then
        echo "❌ FAIL: $key is still <pending-deployment> in $config_file." >&2
        errors=$((errors + 1))
      fi
    done < "$config_file"
  fi

  if [ -z "$TOKEN" ]; then
    echo "❌ FAIL: TOKEN is not set. Pubnet has no default: set TOKEN=<pubnet asset contract id>." >&2
    errors=$((errors + 1))
  elif ! is_checksum_valid_contract_id "$TOKEN"; then
    echo "❌ FAIL: TOKEN is not a checksum-valid 56-character contract address (C...)." >&2
    errors=$((errors + 1))
  else
    local testnet_env="deployments/testnet.env"
    local testnet_token=""
    if [ -f "$testnet_env" ]; then
      testnet_token=$(sed -n 's/^TOKEN_ADDRESS=//p' "$testnet_env" | head -n 1)
    fi
    if [ "$TOKEN" = "$testnet_token" ] || \
       [ "$TOKEN" = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC" ]; then
      echo "❌ FAIL: TOKEN is the testnet token contract; pubnet requires a pubnet asset contract address." >&2
      errors=$((errors + 1))
    fi
  fi

  if [[ ! "$REFUND_WINDOW_LEDGERS" =~ ^[1-9][0-9]*$ ]]; then
    echo "❌ FAIL: REFUND_WINDOW_LEDGERS must be a positive integer for pubnet; 0 disables the window in the guide but is not accepted here." >&2
    errors=$((errors + 1))
  fi

  [ "$errors" -gt 0 ] && return 1
  return 0
}

probe_pubnet_network() {
  curl -fsS --max-time 10 -o /dev/null https://horizon.stellar.org/ >/dev/null 2>&1
}

validate_pubnet_network() {
  if ! probe_pubnet_network; then
    echo "❌ FAIL: Pubnet network is unreachable at https://horizon.stellar.org/." >&2
    return 1
  fi
  return 0
}

validate_pubnet_artifacts() {
  local errors=0

  if [ ! -f "$ANCHOR_WASM" ]; then
    echo "❌ FAIL: Missing WASM artifact: $ANCHOR_WASM." >&2
    errors=$((errors + 1))
  fi
  if [ ! -f "$VAULT_WASM" ]; then
    echo "❌ FAIL: Missing WASM artifact: $VAULT_WASM." >&2
    errors=$((errors + 1))
  fi

  if [[ ! "$ANCHOR_HASH" =~ ^[0-9a-f]{64}$ ]]; then
    echo "❌ FAIL: ReceiptAnchor artifact hash is unknown or invalid." >&2
    errors=$((errors + 1))
  fi
  if [[ ! "$VAULT_HASH" =~ ^[0-9a-f]{64}$ ]]; then
    echo "❌ FAIL: RefundVault artifact hash is unknown or invalid." >&2
    errors=$((errors + 1))
  fi

  [ "$errors" -gt 0 ] && return 1
  return 0
}

# Every artifact must exist before anything is uploaded or deployed: a missing
# one found later would leave contracts on chain, paying rent, half set up.
require_artifacts() {
  local errors=0 wasm
  for wasm in "$@"; do
    if [ ! -f "$wasm" ]; then
      echo "❌ FAIL: Missing WASM artifact: $wasm." >&2
      errors=$((errors + 1))
    fi
  done
  [ "$errors" -gt 0 ] && return 1
  return 0
}

# Hash both artifacts into ANCHOR_HASH / VAULT_HASH. Every network deploys
# through this, not only pubnet: a contract whose hash cannot be computed is
# not deployed, so the recorded deployments/<network>.env never carries a
# value that is not the digest of what was uploaded.
compute_artifact_hashes() {
  ANCHOR_HASH=""
  VAULT_HASH=""
  if ! ANCHOR_HASH=$(sha256_of "$ANCHOR_WASM"); then
    echo "❌ FAIL: cannot compute the SHA-256 of $ANCHOR_WASM." >&2
    return 1
  fi
  if ! VAULT_HASH=$(sha256_of "$VAULT_WASM"); then
    echo "❌ FAIL: cannot compute the SHA-256 of $VAULT_WASM." >&2
    return 1
  fi
  return 0
}

# Back up an existing deployment pointer before it is overwritten (#1042).
# Non-destructive: the file is copied, never moved. Prints the backup path on
# stdout (empty when there was nothing to back up) and a human line on stderr,
# so a caller can capture the path with `$(...)`. Safe to call from tests.
backup_env_file() {
  local out_file="$1" backup=""
  if [ -f "$out_file" ]; then
    backup="$out_file.bak.$(date +%s)"
    cp "$out_file" "$backup"
    echo "Backed up previous $out_file -> $backup" >&2
  fi
  printf '%s' "$backup"
}

# Print a concise unified diff of the recorded VALUES between two env files,
# ignoring comment/header lines (which always carry a fresh timestamp and
# commit) so only changed contract ids, versions and WASM hashes show (#1042).
# Prints nothing and returns 0 when the values are identical. Safe from tests.
diff_env_values() {
  local old="$1" new="$2"
  diff -u <(grep -v '^#' "$old") <(grep -v '^#' "$new") || true
}

# Whether post-deployment version verification runs for a network (#1043).
# Verification runs on both testnet and pubnet; a stale-bytecode testnet deploy
# must not pass silently. Returns 0 (verify) or 1 (skip). Safe from tests.
should_verify_network() {
  [ "$1" = "pubnet" ] || [ "$1" = "testnet" ]
}

# Parse command-line arguments.  Safe to call from tests.
parse_args() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --network)
        if [ -z "${2:-}" ]; then
          echo "Error: --network requires a value" >&2
          exit 1
        fi
        NETWORK="$2"
        shift 2
        ;;
      *)
        echo "Error: unknown argument '$1'" >&2
        echo "Usage: $0 [--network testnet|futurenet|pubnet]" >&2
        exit 1
        ;;
    esac
  done

  # Checked here, not per flag, so a NETWORK taken from the environment is
  # covered too. A typo such as `puubnet` would otherwise skip the pubnet gate.
  case "$NETWORK" in
    testnet | futurenet | pubnet) ;;
    *)
      echo "Error: unknown network '$NETWORK'. Accepted: testnet, futurenet, pubnet." >&2
      exit 1
      ;;
  esac
}

# Validate pubnet deployment prerequisites.
# Exits with a non-zero status if any check fails.
validate_pubnet() {
  local errors=0

  echo ""
  echo "🔒 Pubnet pre-flight checks"
  echo "----------------------------------------------------------"

  # 1. Clean working tree
  if ! git diff --quiet 2>/dev/null; then
    echo "❌ FAIL: Working tree has uncommitted changes." >&2
    echo "   Commit or stash all changes before deploying to pubnet." >&2
    errors=$((errors + 1))
  fi
  if ! git diff --cached --quiet 2>/dev/null; then
    echo "❌ FAIL: Staged changes in working tree." >&2
    echo "   Commit or unstage all changes before deploying to pubnet." >&2
    errors=$((errors + 1))
  fi
  # Neither diff reports an untracked file, yet the build can pick one up, so
  # the recorded commit SHA would not describe the deployed bytecode.
  local untracked
  untracked=$(git ls-files --others --exclude-standard -- ':/' 2>/dev/null)
  if [ -n "$untracked" ]; then
    echo "❌ FAIL: Untracked files in the working tree:" >&2
    printf '%s\n' "$untracked" | sed 's/^/   /' >&2
    echo "   Commit or remove them before deploying to pubnet." >&2
    errors=$((errors + 1))
  fi

  # 2. Current branch is main
  local branch
  branch=$(git rev-parse --abbrev-ref HEAD 2>/dev/null || echo "unknown")
  if [ "$branch" != "main" ]; then
    echo "❌ FAIL: Current branch is '$branch', not 'main'." >&2
    echo "   Pubnet deployments must originate from the main branch." >&2
    errors=$((errors + 1))
  fi

  # 3. Commit SHA
  local commit_sha
  commit_sha=$(git rev-parse HEAD 2>/dev/null || echo "unknown")
  if [ "$commit_sha" = "unknown" ]; then
    echo "❌ FAIL: Cannot determine commit SHA." >&2
    errors=$((errors + 1))
  fi

  # 4. Recorded and effective pubnet configuration
  if ! validate_pubnet_config; then
    errors=$((errors + 1))
  fi

  # 5. Pubnet reachability
  if ! validate_pubnet_network; then
    errors=$((errors + 1))
  fi

  if [ "$errors" -gt 0 ]; then
    echo "" >&2
    echo "❌ $errors pre-flight check(s) failed. Aborting." >&2
    exit 1
  fi

  echo "✅ Working tree is clean"
  echo "✅ Branch is main"
  echo "✅ Commit SHA: $commit_sha"
  echo "✅ Pubnet configuration is valid"
  echo "✅ Pubnet network is reachable"
  echo ""
}

# ---------------------------------------------------------------------------
# Argument parsing
# ---------------------------------------------------------------------------
parse_args "$@"
apply_token_default

# ---------------------------------------------------------------------------
# Pubnet safety gate: all validation and confirmation happens BEFORE any
# deploy command.  This is the single control point for pubnet access.
# ---------------------------------------------------------------------------
if [ "$NETWORK" = "pubnet" ]; then
  validate_pubnet
fi

# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------
# Fail fast, before spending time on the build, if we would not be able to
# compute the artifact hashes afterwards (#1133).
require_hash_tool
echo "🚀 Building contracts..."
stellar contract build
# Not a default workspace member, so the command above does not build it.
stellar contract build --manifest-path contracts/refund-policy-time/Cargo.toml

# ---------------------------------------------------------------------------
# Compute WASM hashes (must be after build, before deploy)
# ---------------------------------------------------------------------------
ANCHOR_WASM="target/wasm32v1-none/release/receipt_anchor.wasm"
VAULT_WASM="target/wasm32v1-none/release/refund_vault.wasm"
SHARD_WASM="target/wasm32v1-none/release/receipt_shard.wasm"
POLICY_WASM="target/wasm32v1-none/release/refund_policy_time.wasm"
require_artifacts "$ANCHOR_WASM" "$VAULT_WASM" "$SHARD_WASM" "$POLICY_WASM" || {
  echo "❌ Aborting before anything is deployed." >&2
  exit 1
}

if ! compute_artifact_hashes; then
  echo "❌ Artifact hashing failed. Aborting before any deploy command." >&2
  exit 1
fi
if ! SHARD_HASH=$(sha256_of "$SHARD_WASM") || ! POLICY_HASH=$(sha256_of "$POLICY_WASM"); then
  echo "❌ Artifact hashing failed. Aborting before any deploy command." >&2
  exit 1
fi

ANCHOR_VERSION=$(grep -m 1 "^version" contracts/receipt-anchor/Cargo.toml | cut -d '"' -f 2)
VAULT_VERSION=$(grep -m 1 "^version" contracts/refund-vault/Cargo.toml | cut -d '"' -f 2)
COMMIT_SHA=$(git rev-parse HEAD 2>/dev/null || echo "unknown")

# ---------------------------------------------------------------------------
# Pubnet: display artifacts and require explicit WASM hash confirmation
# ---------------------------------------------------------------------------
if [ "$NETWORK" = "pubnet" ]; then
  if ! validate_pubnet_artifacts; then
    echo "❌ Pubnet artifact verification failed. Aborting." >&2
    exit 1
  fi

  echo ""
  echo "==========================================================="
  echo "⚠️  PUBNET DEPLOYMENT — ARTIFACT VERIFICATION"
  echo "==========================================================="
  echo ""
  echo "Contract versions: ReceiptAnchor $ANCHOR_VERSION, RefundVault $VAULT_VERSION"
  echo "Commit SHA:        $COMMIT_SHA"
  echo ""
  echo "WASM artifacts to deploy:"
  echo "  ReceiptAnchor  $ANCHOR_HASH  ($ANCHOR_WASM)"
  echo "  RefundVault    $VAULT_HASH   ($VAULT_WASM)"
  echo "  ReceiptShard   $SHARD_HASH  ($SHARD_WASM)"
  echo "  TimePolicy     $POLICY_HASH  ($POLICY_WASM)"
  echo ""
  echo "Token:   $TOKEN"
  echo "Refund window: $REFUND_WINDOW_LEDGERS ledgers"
  echo ""
  read -r -p "Type YES to confirm these are the correct artifacts for pubnet: " confirm
  if [ "$confirm" != "YES" ]; then
    echo "Aborted: confirmation not received." >&2
    exit 1
  fi
  echo ""
fi

# ---------------------------------------------------------------------------
# Identity setup
# ---------------------------------------------------------------------------
echo "🔑 Using identity '$IDENTITY' on network '$NETWORK'..."
if ! stellar keys address "$IDENTITY" >/dev/null 2>&1; then
  echo "   Identity not found, generating..."
  stellar keys generate "$IDENTITY" --network "$NETWORK"
fi
DEPLOYER=$(stellar keys address "$IDENTITY")
echo "   Deployer address: $DEPLOYER"

if [ "$NETWORK" = "testnet" ] || [ "$NETWORK" = "futurenet" ]; then
  echo "💎 Ensuring deployer is funded..."
  stellar keys fund "$IDENTITY" --network "$NETWORK" || true
fi

# ---------------------------------------------------------------------------
# Deploy
# ---------------------------------------------------------------------------
# The anchor deploys its own shards, so it only needs the shard code on chain.
echo "📦 Uploading ReceiptShard WASM..."
SHARD_WASM_HASH=$(stellar contract upload \
  --wasm "$SHARD_WASM" \
  --source "$IDENTITY" --network "$NETWORK" | tail -n 1)
if [[ ! "$SHARD_WASM_HASH" =~ ^[0-9a-f]{64}$ ]]; then
  echo "❌ FAIL: ReceiptShard upload did not return a wasm hash: '$SHARD_WASM_HASH'." >&2
  exit 1
fi
echo "   ReceiptShard wasm hash: $SHARD_WASM_HASH"

echo "🚢 Deploying ReceiptAnchor..."
ANCHOR_ID=$(stellar contract deploy \
  --wasm "$ANCHOR_WASM" \
  --source "$IDENTITY" --network "$NETWORK" 2>/dev/null | tail -n 1)
echo "   ReceiptAnchor: $ANCHOR_ID"

echo "⚙️  Initializing ReceiptAnchor..."
stellar contract invoke --id "$ANCHOR_ID" --source "$IDENTITY" --network "$NETWORK" \
  -- initialize --merchant "$DEPLOYER" --shard_wasm_hash "$SHARD_WASM_HASH"

# A vault with a refund window rejects every refund unless it has a time policy
# contract to evaluate the window.
POLICY_ID=""
TIME_POLICY=null
if [ "$REFUND_WINDOW_LEDGERS" != "0" ]; then
  echo "🚢 Deploying RefundPolicyTime..."
  POLICY_ID=$(stellar contract deploy \
    --wasm "$POLICY_WASM" \
    --source "$IDENTITY" --network "$NETWORK" 2>/dev/null | tail -n 1)
  echo "   RefundPolicyTime: $POLICY_ID"
  TIME_POLICY="\"$POLICY_ID\""
fi

# RefundVault is initialized by its constructor, so the arguments go to deploy.
VAULT_INIT=$(printf '{"merchant":"%s","token":"%s","time_policy":%s,"vdf_policy":null,"fee_bps":0,"fee_recipient":null,"refund_window":%s,"deadline":0,"vdf_delay":0}' \
  "$DEPLOYER" "$TOKEN" "$TIME_POLICY" "$REFUND_WINDOW_LEDGERS")

echo "🚢 Deploying RefundVault..."
VAULT_ID=$(stellar contract deploy \
  --wasm "$VAULT_WASM" \
  --source "$IDENTITY" --network "$NETWORK" \
  -- --init "$VAULT_INIT" | tail -n 1)
echo "   RefundVault: $VAULT_ID"

# ---------------------------------------------------------------------------
# Record deployment metadata
# ---------------------------------------------------------------------------
mkdir -p "$OUT_DIR"
OUT_FILE="$OUT_DIR/$NETWORK.env"
HISTORY_FILE="$OUT_DIR/$NETWORK.history.env"
DEPLOY_TS=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

# Before overwriting the current pointer, preserve the previous one (#1042).
# The append-only history file below keeps the full record, but a timestamped
# backup of the pointer itself gives operators an immediate, single-file
# rollback reference if a redeploy writes an unintended WASM revision or
# contract id. The backup is made only when a pointer already exists.
PREV_OUT_FILE="$(backup_env_file "$OUT_FILE")"

# "Current" pointer: the ids the dashboard reads, rewritten on every deploy so
# the live addresses are trivial to find. The variable names are a consumed
# contract and must not change. See DEPLOYMENTS.md.
cat > "$OUT_FILE" <<EOF
# Generated by deploy.sh on $DEPLOY_TS
# Network: $NETWORK
# Commit: $COMMIT_SHA
# Current ids for $NETWORK. Every past deploy is kept in $NETWORK.history.env.
NEXT_PUBLIC_RECEIPT_ANCHOR_ID=$ANCHOR_ID
NEXT_PUBLIC_REFUND_VAULT_ID=$VAULT_ID
MERCHANT_ADDRESS=$DEPLOYER
TOKEN_ADDRESS=$TOKEN
REFUND_WINDOW_LEDGERS=$REFUND_WINDOW_LEDGERS
RECEIPT_ANCHOR_VERSION=$ANCHOR_VERSION
RECEIPT_ANCHOR_WASM_HASH=$ANCHOR_HASH
REFUND_VAULT_VERSION=$VAULT_VERSION
REFUND_VAULT_WASM_HASH=$VAULT_HASH
EOF

# Concise diff of the recorded VALUES (comment/header lines, which always carry
# a fresh timestamp and commit, are excluded) so a redeploy shows exactly which
# contract ids, versions or WASM hashes changed. `diff` exits non-zero when the
# files differ -- expected here -- so it must not trip `set -e`.
if [ -n "$PREV_OUT_FILE" ]; then
  env_diff="$(diff_env_values "$PREV_OUT_FILE" "$OUT_FILE")"
  if [ -n "$env_diff" ]; then
    echo "Changes from the previous $NETWORK deployment record:"
    printf '%s\n' "$env_diff"
  else
    echo "No value changes from the previous $NETWORK deployment record."
  fi
fi

# Append-only trail: a redeploy must never erase the record of the one before
# it (#1134). Each deploy appends one dated block, so the file is the full
# history of what was deployed to this network. Same variable names as the
# pointer file, so a tool can still parse it block by block.
cat >> "$HISTORY_FILE" <<EOF

# ===========================================================================
# Deployed $DEPLOY_TS (commit $COMMIT_SHA)
NEXT_PUBLIC_RECEIPT_ANCHOR_ID=$ANCHOR_ID
NEXT_PUBLIC_REFUND_VAULT_ID=$VAULT_ID
MERCHANT_ADDRESS=$DEPLOYER
TOKEN_ADDRESS=$TOKEN
REFUND_WINDOW_LEDGERS=$REFUND_WINDOW_LEDGERS
RECEIPT_ANCHOR_VERSION=$ANCHOR_VERSION
RECEIPT_ANCHOR_WASM_HASH=$ANCHOR_HASH
REFUND_VAULT_VERSION=$VAULT_VERSION
REFUND_VAULT_WASM_HASH=$VAULT_HASH
RECEIPT_SHARD_WASM_HASH=$SHARD_WASM_HASH
REFUND_POLICY_TIME_ID=$POLICY_ID
REFUND_POLICY_TIME_WASM_HASH=$POLICY_HASH
EOF

echo ""
echo "==========================================================="
echo "🎉 DEPLOYMENT COMPLETE"
echo "==========================================================="
cat "$OUT_FILE"
echo "==========================================================="
echo "Recorded to $OUT_FILE — commit this file."
echo "Appended to $HISTORY_FILE — the append-only deployment trail; commit it too."
echo "Explorer: https://stellar.expert/explorer/$NETWORK/contract/$ANCHOR_ID"
echo "          https://stellar.expert/explorer/$NETWORK/contract/$VAULT_ID"

# ---------------------------------------------------------------------------
# Post-deployment verification (testnet and pubnet)
# ---------------------------------------------------------------------------
# Runs on testnet as well as pubnet (#1043): a testnet deploy built from stale
# bytecode or a mismatched workspace used to print the success banner without
# ever confirming the deployed contract reports the built version. Verifying on
# both networks catches a bytecode/version mismatch immediately and aborts with
# a non-zero exit instead of passing silently.
if should_verify_network "$NETWORK"; then
  echo ""
  echo "🔍 Verifying deployed contract code..."
  verify_ok=true

  verify_contract_version "ReceiptAnchor" "$ANCHOR_ID" "$ANCHOR_VERSION" || verify_ok=false
  verify_contract_version "RefundVault" "$VAULT_ID" "$VAULT_VERSION" || verify_ok=false

  if [ "$verify_ok" = false ]; then
    echo "" >&2
    echo "❌ Post-deployment verification FAILED. Review the output above." >&2
    echo "   Deployment metadata has been written to $OUT_FILE." >&2
    exit 1
  fi

  echo "✅ Deployed contract code matches the built artifacts"
  echo ""
  echo "==========================================================="
  echo "✅ $(printf '%s' "$NETWORK" | tr '[:lower:]' '[:upper:]') DEPLOYMENT VERIFIED"
  echo "==========================================================="
fi
