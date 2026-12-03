#!/usr/bin/env bash
# Create (idempotently) the two protected GitHub Environments the release pipeline waits on, each with the owner as
# the required reviewer and deployments limited to v* tags. Needs a gh login with admin rights on the repository.
#   scripts/release/setup-environments.sh [OWNER/REPO] [REVIEWER_LOGIN]
# `release`          approves: publishing the GitHub release and site, Homebrew/AUR, TestFlight, Play beta track.
# `release-promote`  approves: Microsoft Store, Google Play production, App Review, Flathub.
set -euo pipefail
repo=${1:-blaineam/SnapEye}; reviewer=${2:-blaineam}
rid=$(gh api "users/$reviewer" --jq .id)
for env in release release-promote; do
  gh api -X PUT "repos/$repo/environments/$env" --input - >/dev/null <<JSON
{"reviewers":[{"type":"User","id":$rid}],"prevent_self_review":false,"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}
JSON
  existing=$(gh api "repos/$repo/environments/$env/deployment-branch-policies" --jq '[.branch_policies[] | select(.name=="v*" and .type=="tag")] | length')
  if [ "$existing" = 0 ]; then
    gh api -X POST "repos/$repo/environments/$env/deployment-branch-policies" -f name='v*' -f type=tag >/dev/null
  fi
  echo "environment $env: required reviewer $reviewer, deployments only from v* tags"
done
