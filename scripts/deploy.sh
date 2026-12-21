#!/bin/sh
set -eu

branch=$1
unit=$2
fail() { echo "$*" >&2; exit 1; }

case "$unit" in
    ''|[-.]*|*[!a-zA-Z0-9_.@-]*) fail "Set SERVICE for deploy or TEST_SERVICE for deploy-testing to a single systemd service name" ;;
esac
case "$unit" in
    *.service) ;;
    *) unit=$unit.service ;;
esac
[ "$(git branch --show-current)" = "$branch" ] || fail "Expected branch $branch"
changes=$(git status --porcelain)
[ -z "$changes" ] || fail "Deployment checkout has local changes"

binary="$(pwd -P)/target/release/pacemanbot"
start=$(systemctl show --property=ExecStart --value "$unit")
case "$start" in
    "{ path=$binary ;"*) ;;
    *) fail "Expected $unit to run $binary directly. Check systemctl cat $unit" ;;
esac

previous=$(git rev-parse HEAD)
git fetch origin "$branch"
git merge-base --is-ancestor HEAD FETCH_HEAD || fail "Local commits prevent a fast-forward"
git merge --ff-only FETCH_HEAD
echo "Updating $unit from $previous to $(git rev-parse HEAD)"
cargo build --release --locked --bin pacemanbot --target-dir target
systemctl restart "$unit"
systemctl is-active --quiet "$unit"
