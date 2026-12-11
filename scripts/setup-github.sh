#!/usr/bin/env bash
set -euo pipefail

# Apply Shelfmark's GitHub configuration: squash-only merges, automatic
# head-branch deletion, the label taxonomy, and `main` branch protection.
#
# Usage:
#   ./scripts/setup-github.sh [--dry-run] [--force] [--repo owner/name]
#
# Requires the `gh` CLI authenticated as a repository admin. Re-running is
# safe: labels are upserted and branch protection is replaced with this
# configuration. See docs/PROCESS.md for the rules being applied.

DRY_RUN=false
FORCE=false
REPO="${GITHUB_REPOSITORY:-}"
BRANCH="main"

# Must match the job `name:` values in .github/workflows/ci.yml.
REQUIRED_CHECKS=(check msrv licenses)

# name|color|description
LABELS=(
  "type/bug|d73a4a|Something is broken or behaves incorrectly"
  "type/feature|1d76db|New user-visible capability"
  "type/docs|0075ca|Documentation only"
  "type/perf|fbca04|Performance or resource-use improvement"
  "type/security|b60205|Security or privacy impact"
  "area/store|c2e0c6|Library, session, and persistence"
  "area/ui|bfd4f2|Windows, views, menus, and interactions"
  "area/release|d4c5f9|Packaging, signing, CI, and distribution"
  "area/docs|fef2c0|README, guides, and process documentation"
  "priority/p0|b60205|Blocks a release or risks data loss"
  "priority/p1|d93f0b|Important; target the next release"
  "priority/p2|fbca04|Nice to have; scheduled when capacity allows"
  "good first issue|7057ff|Small, well-scoped, and needs no deep context"
  "help wanted|008672|Maintainers welcome outside contributions"
)

usage() {
  cat <<'USAGE'
Usage: ./scripts/setup-github.sh [options]

Applies repository merge settings, the label taxonomy, and main branch
protection to the Shelfmark GitHub repository.

Options:
  --dry-run        Print every change without performing any write.
  --force          Apply branch protection even when a required check has not
                   reported on main yet. Use only when the checks are about to
                   start reporting.
  --repo OWNER/NAME
                   Target repository. Defaults to $GITHUB_REPOSITORY, then the
                   origin remote of the current checkout.
  -h, --help       Show this help.
USAGE
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

section() {
  printf '\n%s\n' "$1"
}

# Echo the command in a dry run; execute it otherwise, naming the step on failure.
apply() {
  local step="$1"
  shift
  if $DRY_RUN; then
    printf '  + %s\n' "$*"
    return 0
  fi
  if ! "$@"; then
    die "$step failed. Check that the authenticated account has admin access to $REPO and the 'repo' scope (see docs/PROCESS.md)."
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run)
      DRY_RUN=true
      shift
      ;;
    --force)
      FORCE=true
      shift
      ;;
    --repo)
      [[ $# -ge 2 && -n "$2" ]] || die "--repo needs an OWNER/NAME value"
      REPO="$2"
      shift 2
      ;;
    --repo=*)
      REPO="${1#*=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      die "unknown option: $1"
      ;;
  esac
done

if [[ -z "$REPO" ]]; then
  origin_url="$(git remote get-url origin 2>/dev/null || true)"
  case "$origin_url" in
    git@github.com:*)
      REPO="${origin_url#git@github.com:}"
      ;;
    https://github.com/*)
      REPO="${origin_url#https://github.com/}"
      ;;
    ssh://git@github.com/*)
      REPO="${origin_url#ssh://git@github.com/}"
      ;;
    "")
      die "could not read the origin remote. Pass --repo OWNER/NAME."
      ;;
    *)
      die "origin is not a GitHub remote (got '$origin_url'). Pass --repo OWNER/NAME."
      ;;
  esac
  REPO="${REPO%.git}"
fi

[[ "$REPO" == */* ]] || die "invalid repository '$REPO'. Pass --repo OWNER/NAME."

section "Repository: $REPO (branch: $BRANCH)"
if $DRY_RUN; then
  echo "  dry run: no writes will be performed"
else
  gh auth status >/dev/null 2>&1 || die "the GitHub CLI is not authenticated. Run 'gh auth login' as a repository maintainer, or apply the manual steps in docs/PROCESS.md."

  admin="$(gh api "repos/$REPO" --jq '.permissions.admin' 2>/dev/null || true)"
  if [[ "$admin" != "true" ]]; then
    die "this account does not have admin access to $REPO, so it cannot change repository settings or branch protection.

Ask a repository maintainer to run:
  ./scripts/setup-github.sh
or apply the manual steps in docs/PROCESS.md."
  fi
fi

section "Required checks"
reported="$(gh api "repos/$REPO/commits/$BRANCH/check-runs?per_page=100" --jq '.check_runs[].name' 2>/dev/null || true)"
missing=()
for check in "${REQUIRED_CHECKS[@]}"; do
  if printf '%s\n' "$reported" | grep -Fxq "$check"; then
    printf '  ok: %s\n' "$check"
  else
    printf '  not reported: %s\n' "$check"
    missing+=("$check")
  fi
done
if (( ${#missing[@]} > 0 )); then
  if $FORCE; then
    printf '  warning: requiring checks that have not reported on %s; continuing because --force was passed\n' "$BRANCH" >&2
  elif $DRY_RUN; then
    printf '  warning: a real run would stop here; re-run with --force once these checks report on %s\n' "$BRANCH" >&2
  else
    die "$BRANCH does not report every required check yet: ${missing[*]}.
Requiring a check that never runs would block every merge.

Merge the CI workflow that defines these jobs, wait for one run on $BRANCH,
then re-run this script. Override with --force only if you know the checks
are about to start reporting."
  fi
fi

section "Repository settings"
apply "updating repository merge settings" \
  gh api -X PATCH "repos/$REPO" \
  -F delete_branch_on_merge=true \
  -F allow_squash_merge=true \
  -F allow_merge_commit=false \
  -F allow_rebase_merge=false \
  --silent

section "Labels"
for entry in "${LABELS[@]}"; do
  IFS='|' read -r name color description <<<"$entry"
  apply "creating label '$name'" \
    gh label create "$name" --color "$color" --description "$description" --force --repo "$REPO"
done

checks_json=""
for check in "${REQUIRED_CHECKS[@]}"; do
  checks_json+="${checks_json:+, }\"$check\""
done

protection_body="$(cat <<JSON
{
  "required_status_checks": {
    "strict": true,
    "contexts": [${checks_json}]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": {
    "dismiss_stale_reviews": true,
    "require_code_owner_reviews": false,
    "required_approving_review_count": 1
  },
  "restrictions": null,
  "required_linear_history": true,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "required_conversation_resolution": true,
  "lock_branch": false,
  "allow_fork_syncing": false,
  "block_creations": false
}
JSON
)"

section "Branch protection: $BRANCH"
if $DRY_RUN; then
  printf '  + gh api -X PUT repos/%s/branches/%s/protection --input -\n' "$REPO" "$BRANCH"
  printf '%s\n' "$protection_body" | sed 's/^/      /'
else
  printf '%s\n' "$protection_body" |
    gh api -X PUT "repos/$REPO/branches/$BRANCH/protection" --input - >/dev/null ||
    die "applying $BRANCH branch protection failed. Check admin access and that the status check names match .github/workflows/ci.yml (see docs/PROCESS.md)."
fi

section "Done"
if $DRY_RUN; then
  echo "  dry run: no changes were made"
else
  printf '  Applied repository settings, %d labels, and %s branch protection.\n' "${#LABELS[@]}" "$BRANCH"
  printf '  Verify with: gh api repos/%s/branches/%s/protection\n' "$REPO" "$BRANCH"
fi
