#!/usr/bin/env python3
"""Verify parity between budget.toml ceilings and measurement tests.

Each ``[functions.<name>]`` block in ``budget.toml`` must have a matching
measurement test in the test suite (a Rust test function annotated with a
``#[budget_*_lt(...)]`` macro). Conversely, every measurement test must be
covered by a budget.toml entry, except for the explicit legacy Tier A-only
gates listed in ``LEGACY_TIER_A_ONLY`` below.

Exit codes:
    0 - budget.toml and the measurement test suite are in parity
    1 - a budget entry has no measurement test, a measurement test has no
        budget entry, or the inputs could not be read/parsed
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import defaultdict
from pathlib import Path
from typing import NamedTuple

try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # pragma: no cover - fallback for older Python 3
    try:
        import tomli as tomllib  # type: ignore[no-redef]
    except ModuleNotFoundError:
        tomllib = None  # type: ignore[assignment]


# Tier A measurement tests that intentionally have no [functions.*] entry in
# budget.toml. They run locally with `--features budget-assert` but have no
# Tier B network baseline, either because no pre-funded fixture exists for a
# network simulation or because the contract is not part of the Tier B
# receipt-anchor/refund-vault report. See the comments in budget.toml
# (issues #1132 and the Tier A notes) and docs/BENCHMARKS.md.
#
# Do not add a new test here casually. A new measurement test should get a
# [functions.<name>] entry with a measured ceiling, or this script fails CI.
LEGACY_TIER_A_ONLY = frozenset(
    {
        "budget_anchor_batch_populated_shard",
        "budget_authorize",
        "budget_cancel_stream",
        "budget_claim_batch",
        "budget_claim_stream_fully_elapsed",
        "budget_claim_stream_partially_elapsed",
        "budget_close_channel",
        "budget_create_stream",
        "budget_create_vault_200_vaults",
        "budget_create_vault_50_vaults",
        "budget_create_vault_empty_factory",
        "budget_deploy_for_participants_200_vaults",
        "budget_deploy_for_participants_50_vaults",
        "budget_deploy_for_participants_empty",
        "budget_deploy_to_yield",
        "budget_evaluate_max_delay",
        "budget_evaluate_min_delay",
        "budget_evaluate_no_oracle",
        "budget_evaluate_oracle_fresh_report",
        "budget_evaluate_oracle_traps",
        "budget_evaluate_zero_delay",
        "budget_extend_refund_ttl",
        "budget_generate_randomness",
        "budget_get_vaults_200",
        "budget_get_vaults_50",
        "budget_mutual_close",
        "budget_pause_stream",
        "budget_propose",
        "budget_request_fallback_dispute",
        "budget_resume_stream",
        "budget_settle_at_cap",
        "budget_settle_at_min_boundary",
        "budget_settle_fallback_dispute",
        "budget_verify_receipt_depth_5",
        "budget_verify_receipt_leaf_depth_1",
        "budget_verify_receipt_leaf_depth_10",
        "budget_verify_receipt_max_proof_len",
        "budget_vote",
        "budget_vote_anonymous",
        "execute_batch_1_call_cpu_budget",
        "execute_batch_20_calls_cpu_budget",
        "execute_batch_5_calls_cpu_budget",
        "rotate_10_signers_cpu_budget",
    }
)

BUDGET_ATTR_RE = re.compile(r"#\[\s*budget_[A-Za-z0-9_]*_lt\s*\(")
FN_RE = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(")
SECTION_RE = re.compile(r"^\s*\[\s*functions\.([A-Za-z0-9_.-]+)\s*\]\s*$")


class MeasurementTest(NamedTuple):
    name: str
    file: Path
    line: int


def normalize_name(name: str) -> str:
    """Map a budget key or test function name to a comparable form.

    Measurement test functions conventionally start with ``budget_`` (for
    example ``budget_refund``), and some add the word ``count`` to describe a
    batch-size dimension (``budget_anchor_batch_count_1`` for the
    ``anchor_batch_1`` manifest key). Strip the prefix and the optional
    ``count`` token so both spellings match.
    """
    if name.startswith("budget_"):
        name = name[len("budget_") :]
    tokens = [token for token in name.split("_") if token != "count"]
    return "_".join(tokens)


def load_budget_functions(budget_path: Path) -> list[str]:
    if not budget_path.is_file():
        raise FileNotFoundError(f"budget manifest not found: {budget_path}")
    raw = budget_path.read_text(encoding="utf-8")
    if tomllib is not None:
        try:
            data = tomllib.loads(raw)
        except Exception as exc:  # TOML syntax errors must fail loudly
            raise ValueError(f"could not parse {budget_path}: {exc}") from exc
        functions = data.get("functions", {})
        if not isinstance(functions, dict):
            raise ValueError(f"{budget_path}: [functions] must be a table")
        return sorted(functions.keys())

    # Minimal fallback for Python versions without tomllib/tomli. It only
    # needs section names; full parsing is still preferable when available.
    keys: list[str] = []
    for line in raw.splitlines():
        match = SECTION_RE.match(line)
        if match:
            keys.append(match.group(1))
    if not keys and "[functions." in raw:
        raise ValueError(
            f"{budget_path}: no [functions.*] sections found; install tomllib/tomli"
        )
    return sorted(set(keys))


def find_measurement_tests(root: Path) -> list[MeasurementTest]:
    tests: list[MeasurementTest] = []
    search_roots = [root / "contracts", root / "tests"]
    rs_files: list[Path] = []
    for base in search_roots:
        if base.is_dir():
            rs_files.extend(sorted(base.rglob("*.rs")))
    if not rs_files:
        raise FileNotFoundError(
            f"no Rust test files found under {root / 'contracts'} or {root / 'tests'}"
        )

    for path in rs_files:
        if "target" in path.parts:
            continue
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except UnicodeDecodeError as exc:
            raise ValueError(f"could not decode {path}: {exc}") from exc

        pending_attr = False
        for lineno, line in enumerate(lines, start=1):
            stripped = line.strip()
            if stripped.startswith("//"):
                continue
            if stripped.startswith("#[") and BUDGET_ATTR_RE.search(stripped):
                pending_attr = True
                continue
            if not pending_attr:
                continue
            match = FN_RE.search(stripped)
            if match:
                tests.append(MeasurementTest(match.group(1), path, lineno))
                pending_attr = False
    return tests


def check_manifest(root: Path, budget_path: Path) -> list[str]:
    errors: list[str] = []
    budget_keys = load_budget_functions(budget_path)
    tests = find_measurement_tests(root)

    tests_by_normalized: dict[str, list[MeasurementTest]] = defaultdict(list)
    for test in tests:
        tests_by_normalized[normalize_name(test.name)].append(test)

    # Direction 1: every budget.toml function needs a measurement test.
    for key in budget_keys:
        normalized = normalize_name(key)
        if normalized not in tests_by_normalized:
            expected = f"budget_{normalized}"
            errors.append(
                f"{budget_path}: [functions.{key}] has no matching measurement test. "
                f"Expected a Rust test named '{expected}' (or a name that normalizes "
                f"to '{normalized}') annotated with #[budget_cpu_lt(...)]. "
                "Add the measurement test or remove the stale budget entry."
            )

    # Direction 2: every measurement test needs a budget.toml entry, unless it
    # is explicitly recorded as a legacy Tier A-only gate.
    manifest_normalized = {normalize_name(key) for key in budget_keys}
    for test in tests:
        if normalize_name(test.name) in manifest_normalized:
            continue
        if test.name in LEGACY_TIER_A_ONLY:
            continue
        try:
            rel = test.file.relative_to(root)
        except ValueError:
            rel = test.file
        errors.append(
            f"{rel}:{test.line}: measurement test '{test.name}' has no [functions.*] "
            "entry in budget.toml. If it is a new Tier A gate, measure it and add a "
            "ceiling to budget.toml (do not guess a limit). If it is a legacy "
            "local-only gate without a Tier B baseline, add its name to "
            "LEGACY_TIER_A_ONLY in scripts/check_budget_manifest.py with a reason."
        )

    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Check budget.toml ceilings against measurement tests."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root (default: parent of this script's directory)",
    )
    parser.add_argument(
        "--budget",
        type=Path,
        default=None,
        help="Path to budget.toml (default: <root>/budget.toml)",
    )
    args = parser.parse_args(argv)

    root = args.root.resolve()
    budget_path = args.budget.resolve() if args.budget else root / "budget.toml"

    try:
        errors = check_manifest(root, budget_path)
    except (FileNotFoundError, ValueError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1

    if errors:
        print(
            f"FAIL: budget manifest check found {len(errors)} issue(s):",
            file=sys.stderr,
        )
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    keys = load_budget_functions(budget_path)
    tests = find_measurement_tests(root)
    print(
        f"OK: {len(keys)} budget.toml function entries and {len(tests)} "
        "measurement tests are in parity."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
