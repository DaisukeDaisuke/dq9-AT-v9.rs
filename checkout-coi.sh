#!/usr/bin/env bash
# Git cannot check out a SHA-1 submodule in a SHA-256 superproject. Import
# the upstream history in the parent's format, then verify the actual gitlink.
set -euo pipefail
cd "$(dirname "$0")"
path=vendor/coi-serviceworker
link=$(git rev-parse ":$path")
if [[ ! -e $path/.git ]]; then
    git submodule init -- "$path"
    url=$(git config -f .gitmodules "submodule.$path.url")
    rev=$(git config -f .gitmodules "submodule.$path.upstreamCommit")
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    git clone -q --no-checkout "$url" "$tmp/upstream"
    git -C "$tmp/upstream" branch pinned "$rev"
    git init -q --object-format=sha256 "$tmp/converted"
    git -C "$tmp/upstream" fast-export refs/heads/pinned | git -C "$tmp/converted" fast-import --quiet
    git -C "$tmp/converted" checkout -q --detach "$link"
    git -C "$tmp/converted" remote add origin "$url"
    mkdir -p vendor
    mv -T "$tmp/converted" "$path"
fi
[[ $(git -C "$path" rev-parse HEAD) == "$link" ]] && git -C "$path" diff --quiet HEAD -- || {
    echo "Unexpected submodule revision or edits in $path" >&2
    exit 1
}
