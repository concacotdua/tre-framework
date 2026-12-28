#!/usr/bin/env bash
set -euo pipefail

version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')"
case "$version" in
  0.4.0) previous_tag=v0.3.0 ;;
  1.0.0-rc.1) previous_tag=v0.4.0 ;;
  *) exit 0 ;;
esac
: "${GITHUB_REPOSITORY:?}" "${GITHUB_SHA:?}"
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
giong="$(git rev-parse HEAD:Giong)"
test "$(git -C Giong rev-parse HEAD)" = "$giong"

ancestor() {
  local repo="$1" base="$2" head="$3" result
  result="$(gh api "repos/$repo/compare/$base...$head?per_page=1" --jq .status)"
  [[ "$result" == ahead || "$result" == identical ]]
}

if ! previous="$(gh api "repos/$GITHUB_REPOSITORY/releases/tags/$previous_tag" --jq '(.draft == false) and (.prerelease == false)')" ||
   [[ "$previous" != true ]] || ! ancestor "$GITHUB_REPOSITORY" "$previous_tag" "$GITHUB_SHA"; then
  printf 'Tre %s requires the published %s tag in the locked commit history.\n' "$version" "$previous_tag" >&2
  exit 1
fi

upstream=giong-run/Giong
giong_version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["dependencies"]["giong"]["version"])')"
if [[ ! "$giong_version" =~ ^=([0-9]+\.[0-9]+\.[0-9]+)$ ]]; then
  echo 'The release must pin an exact Gióng registry version.' >&2
  exit 1
fi
upstream_tag="v${BASH_REMATCH[1]}"
if ! tagged_commit="$(gh api "repos/$upstream/commits/$upstream_tag" --jq .sha)" ||
   [[ "$tagged_commit" != "$giong" ]]; then
  echo "The locked Gióng gitlink must match the official $upstream_tag tag." >&2
  exit 1
fi
if ! ancestor "$upstream" "$giong" main; then
  echo 'The locked Gióng gitlink must be reachable from official upstream main.' >&2
  exit 1
fi
# Upstream merged send_shared in #1227 and closed the equivalent PR #1184.
for pr in 1183 1227; do
  merge_sha="$(gh api "repos/$upstream/pulls/$pr" --jq 'select(.merged == true) | .merge_commit_sha')"
  if [[ ! "$merge_sha" =~ ^[0-9a-f]{40}$ ]] || ! ancestor "$upstream" "$merge_sha" "$giong"; then
    echo "The locked Gióng gitlink must include merged PR #$pr." >&2
    exit 1
  fi
done
if ! git grep -Fq 'socket.send_shared(frame)' -- crates/tre-live/src/regions.rs ||
   ! git grep -Fq 'listener.set_auto_reconnect(false)' -- crates/tre-cli/src/live_regions.rs; then
  echo 'The locked release must use the upstream shared stream and manual reconnect APIs.' >&2
  exit 1
fi
printf 'Verified %s ancestry and Gióng upstream gitlink %s\n' "$previous_tag" "$giong"
