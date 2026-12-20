#!/usr/bin/env bash
# Checks that every `stellar contract deploy` and `invoke` in deploy.sh matches
# the contracts' own specs, without a network.
#
# deploy.sh is run for real, in a scratch directory, against a stand-in
# `stellar` that only records its arguments (once for testnet, once for pubnet,
# which has extra calls). Each recorded call is then compared with the spec
# embedded in the built wasm: the function must exist, every argument it takes
# must be passed and no others, and struct arguments must carry the struct's
# fields. A deploy must pass the constructor's arguments.
#
# Needs the stellar CLI and the built wasm:
#   stellar contract build
#   stellar contract build --manifest-path contracts/refund-policy-time/Cargo.toml
#
# DEPLOY_SCRIPT=<path> checks another copy of the script.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEPLOY_SCRIPT="${DEPLOY_SCRIPT:-$REPO_ROOT/deploy.sh}"
WASM_DIR="$REPO_ROOT/target/wasm32v1-none/release"

REAL_STELLAR="$(command -v stellar)" || {
  echo "Error: the stellar CLI is required." >&2
  exit 1
}
if ! compgen -G "$WASM_DIR/*.wasm" >/dev/null; then
  echo "Error: no wasm in $WASM_DIR; build the contracts first." >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/calls" "$work/ids" \
  "$work/repo/target/wasm32v1-none/release" \
  "$work/repo/contracts/receipt-anchor" "$work/repo/contracts/refund-vault"
cp "$DEPLOY_SCRIPT" "$work/repo/deploy.sh"
cp "$WASM_DIR"/*.wasm "$work/repo/target/wasm32v1-none/release/"
for crate in receipt-anchor refund-vault; do
  cp "$REPO_ROOT/contracts/$crate/Cargo.toml" "$work/repo/contracts/$crate/"
done

cat >"$work/bin/stellar" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
work="$(cd "$(dirname "$0")/.." && pwd)"

value_of() {
  local flag="$1"; shift
  while [ $# -gt 1 ]; do
    if [ "$1" = "$flag" ]; then echo "$2"; return; fi
    shift
  done
}

record() {
  local n
  n=$(find "$work/calls" -type f | wc -l)
  printf '%s\0' "$@" >"$work/calls/$((n + 1000))"
}

case "$1 $2" in
  "keys address") echo "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7" ;;
  "keys "* | "contract build") ;;
  "contract upload")
    sha256sum "$(value_of --wasm "$@")" | cut -d' ' -f1
    ;;
  "contract deploy")
    record "$@"
    name=$(basename "$(value_of --wasm "$@")")
    echo "$name" >"$work/ids/ID_${name%.wasm}"
    echo "ID_${name%.wasm}"
    ;;
  "contract invoke")
    record "$@"
    case " $* " in
      *" get_version "*) echo '"0.3.0"' ;;
    esac
    ;;
  "contract fetch")
    id=$(value_of --id "$@")
    cp "target/wasm32v1-none/release/$(cat "$work/ids/$id")" "$(value_of --out-file "$@")"
    ;;
  *)
    echo "check_deploy_args: unexpected call: stellar $*" >&2
    exit 1
    ;;
esac
MOCK

# The pubnet pre-flight wants a clean `main` checkout and a reachable Horizon.
cat >"$work/bin/git" <<'MOCK'
#!/usr/bin/env bash
case "$*" in
  "rev-parse --abbrev-ref HEAD") echo main ;;
  "rev-parse HEAD") echo 0000000000000000000000000000000000000000 ;;
esac
MOCK
printf '#!/usr/bin/env bash\n' >"$work/bin/curl"
chmod +x "$work/bin/"*

# A well-formed contract address that is not the testnet token.
pubnet_token="CAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQTCQKRMFYYDENBWHA5DYPSBFLM"

for network in testnet pubnet; do
  token=()
  [ "$network" = pubnet ] && token=("TOKEN=$pubnet_token")
  if ! (cd "$work/repo" && echo YES |
    env PATH="$work/bin:$PATH" ${token[@]+"${token[@]}"} \
      bash deploy.sh --network "$network") >"$work/$network.log" 2>&1; then
    echo "Note: deploy.sh stopped early on $network:" >&2
    tail -n 15 "$work/$network.log" >&2
    touch "$work/stopped"
  fi
done

python3 - "$work" "$REAL_STELLAR" <<'PY'
import json
import pathlib
import subprocess
import sys

work, stellar = pathlib.Path(sys.argv[1]), sys.argv[2]
specs = {}


def spec(wasm):
    if wasm not in specs:
        path = work / "repo" / "target" / "wasm32v1-none" / "release" / wasm
        out = subprocess.run(
            [stellar, "contract", "info", "interface", "--wasm", str(path), "--output", "json"],
            check=True, capture_output=True, encoding="utf-8",
        ).stdout
        entries = json.loads(out)
        functions = {e["function_v0"]["name"]: e["function_v0"]["inputs"]
                     for e in entries if "function_v0" in e}
        structs = {e["udt_struct_v0"]["name"]: [f["name"] for f in e["udt_struct_v0"]["fields"]]
                   for e in entries if "udt_struct_v0" in e}
        specs[wasm] = functions, structs
    return specs[wasm]


def value_of(args, flag):
    return args[args.index(flag) + 1]


def check(args):
    """Returns (description, problems) for one recorded call."""
    split = args.index("--") if "--" in args else len(args)
    head, rest = args[:split], args[split + 1:]
    if head[1] == "deploy":
        wasm = pathlib.PurePosixPath(value_of(head, "--wasm")).name
        function, pairs = "__constructor", rest
    else:
        wasm = (work / "ids" / value_of(head, "--id")).read_text().strip()
        function, pairs = rest[0], rest[1:]
    functions, structs = spec(wasm)
    what = f"{head[1]} {wasm} {function}"

    if function not in functions:
        if head[1] == "deploy" and not pairs:
            return what, []
        return what, [f"the contract has no function `{function}`"]

    inputs = {i["name"]: i["type"] for i in functions[function]}
    passed = {}
    for flag, value in zip(pairs[::2], pairs[1::2]):
        passed[flag.removeprefix("--").replace("-", "_")] = value

    problems = [f"`--{n}` is not an argument of `{function}`" for n in passed if n not in inputs]
    for name, kind in inputs.items():
        optional = isinstance(kind, dict) and "option" in kind
        if name not in passed:
            if not optional:
                problems.append(f"missing argument `--{name}`")
            continue
        udt = kind.get("udt", {}).get("name") if isinstance(kind, dict) else None
        if udt in structs:
            fields = set(structs[udt])
            try:
                given = set(json.loads(passed[name]))
            except (ValueError, TypeError):
                problems.append(f"`--{name}` is not a JSON object for `{udt}`")
                continue
            problems += [f"`--{name}` lacks the `{udt}` field `{f}`" for f in sorted(fields - given)]
            problems += [f"`--{name}` has `{f}`, which `{udt}` does not" for f in sorted(given - fields)]
    return what, problems


failed = (work / "stopped").exists()
seen = set()
for call in sorted((work / "calls").iterdir()):
    args = call.read_bytes().decode("utf-8").split("\0")[:-1]
    what, problems = check(args)
    if (what, tuple(problems)) in seen:
        continue
    seen.add((what, tuple(problems)))
    print(("FAIL " if problems else "ok   ") + what)
    for problem in problems:
        print(f"       {problem}")
    failed = failed or bool(problems)

if not seen:
    print("FAIL deploy.sh made no deploy or invoke calls")
    failed = True
sys.exit(1 if failed else 0)
PY
