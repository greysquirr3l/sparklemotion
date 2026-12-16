#!/bin/sh
# Apply the branch protection in branch-protection.json to main.
#
#   ./scripts/apply-branch-protection.sh [owner/repo]
#
# The payload lives in a file rather than inline arguments because it is
# reviewable in a diff and re-appliable after someone edits it in the GitHub UI.
# There is no "sync from GitHub" direction: if protection is changed in the
# settings, that change has to be made here too or the next run reverts it.
#
# Applying this needs the `admin` permission, not just `push`. A
# collaborator with push access gets a 404 from this script rather than a 403,
# because the API refuses to reveal branch protection to a non-admin.
set -eu

REPO="${1:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
BRANCH=main
PAYLOAD="$(dirname "$0")/../.github/branch-protection.json"

if [ ! -f "${PAYLOAD}" ]; then
  echo "missing payload: ${PAYLOAD}" >&2
  exit 1
fi

if ! gh api \
  --method PUT \
  "repos/${REPO}/branches/${BRANCH}/protection" \
  --input "${PAYLOAD}" \
  --silent
then
  echo "could not apply protection to ${REPO}:${BRANCH}" >&2
  echo "check the identity and its permissions with:" >&2
  echo "  gh api user --jq .login" >&2
  echo "  gh api repos/${REPO}/collaborators --jq '.[].login'" >&2
  exit 1
fi

echo "applied ${PAYLOAD} to ${REPO}:${BRANCH}"
