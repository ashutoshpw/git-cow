#!/usr/bin/env bash
set -euo pipefail
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
cd "$root"
root=$(pwd -P)
export HOME="$root" CODEX_HOME="$root/.codex" GIT_CONFIG_NOSYSTEM=1
unset GIT_COW_DISABLE GIT_COW_NO_CODEX_SEED
git-cow install
git-cow install
export PATH="$HOME/.git-cow/bin:$PATH"
git-cow doctor
git-cow run git init -q repo
cd repo
echo committed >tracked
dd if=/dev/urandom of=data bs=65536 count=16 2>/dev/null
git add .
git -c user.name=Test -c user.email=test@example.org commit -qm init
oid=$(git rev-parse HEAD)
export SPROUT_STATS=1 SPROUT_STATS_FILE="$root/stats"
git -C "$PWD" worktree add --detach "$root/with spaces" HEAD
echo changed >"$root/with spaces/data"
test "$(wc -c <data)" -eq 1048576
git worktree remove -f "$root/with spaces"
echo staged >tracked
git add tracked
echo dirty >tracked
echo private >secret
GIT_DIR="$root/repo/.git" GIT_COMMON_DIR="$root/repo/.git" GIT_WORK_TREE="$root/repo" \
 git -c core.hooksPath=/dev/null worktree add --no-track -B agent "$root/claude" "$oid^{commit}"
git branch topic
git -c checkout.workers=2 worktree add --lock --reason test -- "$root/t3" topic
git worktree unlock "$root/t3"
dest="$CODEX_HOME/worktrees/123f/repo"
git -c safe.bareRepository=explicit -c core.hooksPath=/dev/null -c core.fsmonitor= -c attr.tree= -c core.attributesFile= worktree add --detach --no-checkout "$dest" "$oid"
test -e "$dest/data"
git -C "$dest" reset --hard --no-recurse-submodules "$oid"
export XDG_DATA_HOME="$root/data"
oc="$XDG_DATA_HOME/opencode/worktree/$oid/demo"
git worktree add --no-checkout -b opencode/demo "$oc"
test -e "$oc/data"
git -C "$oc" reset --hard
git worktree add --no-checkout -b opencode/other "$root/unrelated"
test ! -e "$root/unrelated/data"
for dir in "$oc" "$dest" "$root/t3" "$root/claude"; do
  test "$(cat "$dir/tracked")" = committed
  test ! -e "$dir/secret"
  test -z "$(git -C "$dir" status --porcelain)"
  cmp data "$dir/data"
done
test "$(cat tracked)" = dirty
test "$(git show :tracked)" = staged
git worktree add --detach --no-checkout ../empty HEAD
test ! -e ../empty/data
GIT_COW_DISABLE=1 git worktree add --detach ../disabled HEAD
test -f ../disabled/data
python3 - "$root/stats" <<'PY'
import json,sys
stats=list(map(json.loads,open(sys.argv[1])))
print(stats)
assert len(stats)==5
if sys.platform=='darwin':
    assert all(s['clone_backend']=='apfs' and s['cloned']>0 and not s['fell_back'] for s in stats)
PY
if git worktree add --detach ../disabled HEAD 2>/dev/null; then exit 1; fi
git-cow uninstall
test ! -L "$root/.git-cow/bin/git"
echo 'Smoke checks passed'
