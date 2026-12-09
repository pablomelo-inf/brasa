#!/usr/bin/env bash
# git push from a workflow, with the workflow's token (checkout leaves none) kept out of the log:
#   GH_TOKEN=... packaging/ci-push.sh [git push options] REFSPEC...
# It pushes to this repository (GITHUB_REPOSITORY), so a step cannot send the token anywhere else.
set -euo pipefail
: "${GH_TOKEN:?GH_TOKEN is not set}" "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY is not set}"
auth=$(printf 'x-access-token:%s' "$GH_TOKEN" | base64 -w0)
echo "::add-mask::$auth"
# The header goes in the environment, not on the command line, where any process of the runner could read it.
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=http.extraheader GIT_CONFIG_VALUE_0="Authorization: basic $auth"
exec git push -q "https://github.com/$GITHUB_REPOSITORY" "$@"
