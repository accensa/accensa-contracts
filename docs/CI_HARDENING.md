# CI Hardening: Action Pinning and Supply-Chain Verification

This document defines the policy for pinning third-party GitHub Actions and
build tools used by this repository's CI workflows. See
[`CI_GATES.md`](CI_GATES.md) for the list of CI gates and runner budgeting.

## Policy

1. Every external action and reusable workflow referenced by `uses:` in
   `.github/workflows/*.yml` must be pinned to a full 40-character commit SHA.
2. Mutable references are not allowed: no `@v4`, `@v7.0.1`, `@main`,
   `@master`, or other tag/branch references.
3. Keep the human-readable release tag or branch in an inline comment next to
   the SHA, for example:

   ```yaml
   - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
   ```

4. All jobs must use the same SHA for the same action. When an action is
   upgraded, update every occurrence in the same change so jobs cannot drift
   onto different versions.
5. When a tag points to an annotated tag object, resolve it to the underlying
   commit SHA before pinning. A tag object's SHA is not a commit SHA.
6. Dependabot or a maintainer may open the bump PR, but the reviewed diff must
   contain the full SHA and the matching version comment. Never merge a bump
   that reintroduces a tag reference.
7. Tool versions installed by scripts (Stellar CLI, `cargo-deny`,
   `cargo-dylint`, the Tollcraft linters, and the `budget_macros` git
   dependency) follow the same principle: pin the version and, where the tool
   is fetched from git, pin the commit revision. Bump the tag/version and the
   commit together.

## Current pins

| Action | Pinned commit SHA | Inline reference | Used by |
| --- | --- | --- | --- |
| `actions/checkout` | `3d3c42e5aac5ba805825da76410c181273ba90b1` | `# v7.0.1` | `ci.yml`, `changelog.yml`, `malware-scan.yml`, `scorecard.yml` |
| `dtolnay/rust-toolchain` | `d915a31d3cb64096b97269d1c7dd6373c82e7d31` | `# master` | `ci.yml` |
| `actions/cache` | `55cc8345863c7cc4c66a329aec7e433d2d1c52a9` | `# v6` | `ci.yml` |
| `peter-evans/repository-dispatch` | `28959ce8df70de7be546dd1250a005dd32156697` | `# v4` | `ci.yml` |
| `Tollcraft/.github/.github/workflows/malware-alert.yml` | `a1c4c27db85190f573e652103f2292b5aab30788` | reusable workflow SHA | `malware-alert.yml` |
| `google/osv-scanner-action/osv-scanner-action` | `32d3cd482bdadfb38b186c0ad1b031902d55d932` | `# v2.7.1` | `malware-scan.yml` |
| `ossf/scorecard-action` | `fa7117db83c52d787ae5a89f350999701505d78e` | `# v2.5.0` | `scorecard.yml` |
| `actions/upload-artifact` | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` | `# v7.0.2` | `scorecard.yml` |
| `github/codeql-action/upload-sarif` | `536ab0cf61cdc964bbc218ac93b5274e7c297b2c` | `# v4` | `scorecard.yml` |

The checkout job in `changelog.yml` and the main `ci` job previously used
different checkout references: one used a mutable tag and the other used a
commit SHA. Both now resolve `actions/checkout` to the same immutable commit
(`3d3c42e5aac5ba805825da76410c181273ba90b1`, release `v7.0.1`). The same
commit is used by the security workflows so every checkout in the repository
runs identical reviewed code.

## Why immutable SHAs

- **Supply-chain integrity.** A tag is mutable. The action owner, or an
  attacker who compromises the action repository, can move a tag to new code
  without any change in this repository. A commit SHA cannot be moved; the
  code that ran yesterday is the code that runs today.
- **Reproducibility.** Two runs of the same commit of this repository execute
  the same action code, which makes CI failures and audit trails meaningful.
- **Reviewability.** The inline tag comment records the intended release, and
  the SHA records the exact bytes. Reviewers can compare both and verify that
  a bump is intentional.
- **Drift prevention.** Mixed conventions across jobs let one job upgrade
  while another stays behind. One SHA per action prevents this configuration
  drift.

## Verifying the policy locally

Run a grep over workflow files before opening a CI-related pull request:

```bash
# List every external action reference.
grep -rn 'uses:' .github/workflows/*.yml

# Fail if an external action is referenced by tag or branch instead of a
# 40-character commit SHA. `./` local actions and docker:// references need a
# separate review and are not used here.
grep -rnE 'uses:[[:space:]]+[^#[:space:]]+@' .github/workflows/*.yml \
  | grep -vE '@[0-9a-f]{40}([[:space:]]|$)'
```

The second command must print nothing. Also check tool pins:

```bash
grep -rnE 'SOROBAN_COST_LINTER_REV|SOROBAN_BUDGET_ASSERT_REV|DENY_VERSION|STELLAR_CLI_VERSION|rev[[:space:]]*=' \
  .github/workflows/ci.yml contracts/*/Cargo.toml
```

## SECURITY.md and vulnerability reporting

Supply-chain issues in CI configuration are handled through the repository's
security policy in [`SECURITY.md`](../SECURITY.md). Report suspected
compromised action pins or workflows privately before opening a public issue.

## Change checklist

- [ ] Every new or changed `uses:` line has a full 40-character commit SHA.
- [ ] An inline comment names the semantic release tag.
- [ ] Repeated uses of the same action share one SHA.
- [ ] Tag-to-commit resolution was done for annotated tags.
- [ ] Tool revisions are pinned in `.github/workflows/ci.yml` and match the
      corresponding lockfile or workflow inputs.
- [ ] The local verification grep prints no unpinned external actions.
