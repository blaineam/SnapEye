#!/usr/bin/env bash
# Create (idempotently) the two GitHub Environments the release pipeline deploys through: deployments limited to v* tags and
# NO required reviewer. A pushed vX.Y.Z tag is the go-ahead; once the whole test wave is green the run publishes and submits by
# itself (the owner removed both approval clicks on 2026-12-30), so push a version tag only when that version is meant to go
# everywhere. Re-running this script must not put a reviewer back: it sends `reviewers: []`.
# Needs a gh login with admin rights on the repository.
#   scripts/release/setup-environments.sh [OWNER/REPO]
# `release`          holds the secrets for: publishing the GitHub release and site, Homebrew/AUR, TestFlight, Play beta track.
# `release-promote`  holds the secrets for: Microsoft Store, Google Play production, App Review, Flathub.
set -euo pipefail
repo=${1:-blaineam/SnapEye}
for env in release release-promote; do
  gh api -X PUT "repos/$repo/environments/$env" --input - >/dev/null <<JSON
{"reviewers":[],"prevent_self_review":false,"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}
JSON
  existing=$(gh api "repos/$repo/environments/$env/deployment-branch-policies" --jq '[.branch_policies[] | select(.name=="v*" and .type=="tag")] | length')
  if [ "$existing" = 0 ]; then
    gh api -X POST "repos/$repo/environments/$env/deployment-branch-policies" -f name='v*' -f type=tag >/dev/null
  fi
  echo "environment $env: no required reviewer, deployments only from v* tags"
done
