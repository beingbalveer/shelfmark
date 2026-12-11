# Development process

Shelfmark is issue-driven: every change starts as an issue, is planned, built on its own branch, reviewed, and squash-merged into `main`. `main` is protected — nothing is pushed to it directly.

This document is the shared reference for the flow, the definitions of ready and done, the label taxonomy, and the merge rules. The same rules apply to maintainers, outside contributors, and automated agents.

## Issue flow

| Status | Owner | What happens | Artifact |
| --- | --- | --- | --- |
| `backlog` | maintainers | An idea or report is captured, labelled, and prioritised. Not scheduled yet. | Issue with a problem statement |
| `todo` | maintainers | The issue meets the Definition of Ready and is scheduled. | Labels, priority, acceptance criteria |
| `ai_planning` | planner | Opt-in planning step: the approach is written down before code. | Plan comment with approach, files, tests, risks |
| `building` | implementer | Work happens on an isolated branch cut from `main`. | Branch/PR summary: changes, tests run, evidence |
| `reviewing` | reviewer | The branch or PR is verified: tests re-run, feature exercised, regressions checked. | One verdict comment |
| `ready_to_merge` | maintainers | Approved and waiting for a human to merge. | Approved PR |
| `done` | — | Merged and accepted. | Squashed merge on `main` |

`blocked` means work cannot continue until a dependency, decision, or credential arrives; the blocking comment names exactly what is missing. `cancelled` closes work that will not be done, with a reason; when another issue covers it, mark it duplicated instead.

Contributors without access to the planning tool follow the same flow with GitHub issues and pull requests: the issue body carries the problem statement and acceptance criteria, the PR description carries the approach and test evidence, and review happens on the PR.

Branches are short-lived and named for the change, for example `process/branch-protection`. Commit subjects use the imperative mood and reference the issue when one exists, for example `Add branch protection setup script (#39)`.

## Definition of Ready

An issue can leave `backlog` for `todo` only when it has:

- [ ] A problem statement describing the current behavior, with evidence (file references, reproduction steps, or screenshots).
- [ ] Acceptance criteria written as a verifiable checklist.
- [ ] Scope and explicit non-goals.
- [ ] Screenshots or a short recording for any user-visible UI change.
- [ ] A linked issue or milestone, at least one `type/*` and one `area/*` label, and a `priority/*` label once scheduled.
- [ ] Dependencies named: other issues, credentials, external services, or decisions.

## Definition of Done

A pull request is ready to merge only when:

- [ ] Every acceptance criterion is verified, with evidence in the PR.
- [ ] Tests were added or updated for new behavior, and the full suite passes.
- [ ] `CHANGELOG.md` has an `Unreleased` entry for user-visible changes.
- [ ] README, docs, and screenshots are updated when behavior, setup, or process changes.
- [ ] CI is green on the required checks (`check`, `msrv`, `licenses`).
- [ ] Packaging changes produce a signed build and the bundle commits no build output.
- [ ] One approving review is on the PR and all conversations are resolved.
- [ ] The branch is up to date with `main` and is merged by squash.

## Pull request rules

- One issue, one PR. Split the issue before starting if it cannot be reviewed as one change.
- Required checks `check`, `msrv`, and `licenses` must pass and cannot be skipped. Branch protection is strict, so the branch must be up to date with `main`.
- One approval from someone other than the author. New commits dismiss stale approvals.
- Every review conversation must be resolved before merge.
- Squash merge only; merge commits and rebase merges are disabled. `main` keeps a linear history.
- Force pushes and deletion of `main` are blocked, including for administrators.
- Head branches are deleted automatically after merge.
- Do not merge your own PR without a review. If an emergency requires it, use the emergency path below and record why on the issue.

## Labels

Every issue gets one `type/*` label, one `area/*` label when the affected area is known, and one `priority/*` label once it is scheduled.

| Label | Color | Meaning |
| --- | --- | --- |
| `type/bug` | `#d73a4a` | Something is broken or behaves incorrectly. |
| `type/feature` | `#1d76db` | New user-visible capability. |
| `type/docs` | `#0075ca` | Documentation only. |
| `type/perf` | `#fbca04` | Performance or resource-use improvement. |
| `type/security` | `#b60205` | Security or privacy impact. |
| `area/store` | `#c2e0c6` | Library, session, and persistence. |
| `area/ui` | `#bfd4f2` | Windows, views, menus, and interactions. |
| `area/release` | `#d4c5f9` | Packaging, signing, CI, and distribution. |
| `area/docs` | `#fef2c0` | README, guides, and process documentation. |
| `priority/p0` | `#b60205` | Blocks a release or risks data loss. |
| `priority/p1` | `#d93f0b` | Important; target the next release. |
| `priority/p2` | `#fbca04` | Nice to have; scheduled when capacity allows. |
| `good first issue` | `#7057ff` | Small, well-scoped, and needs no deep context. |
| `help wanted` | `#008672` | Maintainers welcome outside contributions. |

## Applying the configuration

`scripts/setup-github.sh` applies the repository merge settings, all labels, and `main` branch protection. It is idempotent and safe to re-run.

```bash
# Print every change without writing anything.
./scripts/setup-github.sh --dry-run

# Apply the settings. Requires `gh` authenticated as a repository admin.
./scripts/setup-github.sh
```

The script:

1. Resolves `owner/name` from `--repo`, `$GITHUB_REPOSITORY`, or the `origin` remote.
2. Checks for admin access before writing and exits non-zero with an actionable message when the account cannot change settings.
3. Verifies that `main` has reported each required check and aborts unless `--force` is passed, so the repository is never locked behind a check that never runs.
4. Enables squash-only merges and automatic head-branch deletion.
5. Creates or updates the labels in the table above.
6. Replaces `main` branch protection with the configuration in this document.

The required check names must match the job `name:` values in `.github/workflows/ci.yml` exactly. Until those jobs have run at least once on `main`, the preflight refuses to apply protection; pass `--force` only when the jobs are about to start reporting.

### Manual steps

If you cannot run the script, apply the same configuration in the GitHub UI:

1. **Settings → General → Pull Requests:** enable **Allow squash merging** only, and enable **Automatically delete head branches**.
2. **Settings → Labels:** create every label in the taxonomy above with the same name, color, and meaning.
3. **Settings → Branches → Add branch protection rule** for `main`:
   - Require a pull request before merging, with **1** required approval and **Dismiss stale pull request approvals**.
   - Require status checks to pass: `check`, `msrv`, `licenses`, with **Require branches to be up to date before merging**.
   - Require conversation resolution before merging.
   - Require linear history.
   - Do not allow force pushes.
   - Do not allow deletions.
   - Enable **Do not allow bypassing the above settings** so administrators are covered too.

### Emergency path

If protection blocks a release fix, relax only the rule that is in the way (for example temporarily allow the administrator bypass), merge through the normal path, and restore the setting immediately. Record the reason and a link to the incident on the issue. Do not push directly to `main` without that record.

### Troubleshooting

- `Not Found (HTTP 404)` on the branch protection endpoint usually means the authenticated account is not an administrator, or protection is not configured yet.
- `HTTP 422` about required status checks means a check name does not match a reported job. Compare the `name:` values in `.github/workflows/ci.yml` with `REQUIRED_CHECKS` in the script.
- `Resource not accessible by integration` means the token cannot administer the repository. Run `gh auth login` as a maintainer with the `repo` scope.
