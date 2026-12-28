# git-cow

A Rust executable for macOS and Linux that routes ordinary `git worktree add` commands through [git-sprout](https://github.com/alltuner/git-sprout). Keep using the same Git commands in terminals and coding agents. No prompt changes, repository hooks or system Git replacement.

Git already shares history. Sprout asks the filesystem to share unchanged file data between independent checkouts. Use the same APFS volume on macOS or a reflink-capable Linux filesystem. Metadata, changed blocks, dependencies and build output still take space. Unsupported cases use ordinary Git.

## Install

Use recent Git and stable Rust (1.88 or later). Run as your regular user.

```sh
cargo install git-sprout --locked --version '=0.1.8'
cargo install --git https://github.com/ashutoshpw/git-cow --locked git-cow
git-cow install
export PATH="$HOME/.git-cow/bin:$HOME/.cargo/bin:$PATH"
git-cow doctor
```

Put the export at the end of your login profile (usually `~/.zprofile` on macOS). Restart the application and any background server. Verify with `zsh -lic 'command -v git; git-cow doctor'`. The first result should end in `.git-cow/bin/git`. For one process you can also use `git-cow run PROGRAM [ARGS...]`.

## Verify a real checkout

From a trusted repository with at least one commit, use a fresh destination on the same volume.

```sh
SPROUT_STATS=1 git worktree add --detach ../cow-check HEAD
git -C ../cow-check status --short
git worktree remove ../cow-check
```

Look for `"clone_backend":"apfs"`, a positive `cloned` count and `"fell_back":false`. On Linux the backend is `ficlone`. A successful Git exit alone does not prove sharing. To inspect an agent, export both variables below before launching it. The log can include local paths.

```sh
export SPROUT_STATS=1
export SPROUT_STATS_FILE="$HOME/.git-cow/stats.jsonl"
```

## Agent compatibility

Linux smoke tests used real CLI worktree creation with git-sprout 0.1.8. Each reached the clone operation, fell back on a filesystem without reflinks, and produced an independent checkout. These tests covered worktree setup only. They did not exercise authenticated model sessions, macOS desktop apps or APFS.

| Client tested | Behavior |
|---|---|
| Codex CLI 0.172.0-alpha.2 | `codex --worktree` registers a detached checkout before resetting it. See the exception below. |
| Claude Code 2.1.358 | `claude -w NAME` pins the source through Git environment variables. Redundant bindings to the current primary checkout are cleared for Sprout so its reset targets the new tree. Ambiguous bindings use Git. |
| OpenCode 1.19.6 | Tested the built-in worktree API with `opencode serve --pure`. See the early checkout rules below. |
| T3 Code 0.1.18 | The local server created a locked branch worktree. Its login shell needed the PATH export. T3's own checkout cache can bypass this route. |

Only processes that find this executable on PATH are covered. Absolute Git paths, embedded Git, existing servers and GUI launch environments may bypass it. Check the stats file after creating a worktree. On macOS, start a fully quit desktop app's actual executable from the configured shell if Finder does not propagate PATH.

### OpenCode exception

OpenCode 1.19.6 creates an empty branch worktree and immediately runs `git reset --hard`. git-cow populates the directory early with hooks disabled only for the exact command `git worktree add --no-checkout -b opencode/NAME PATH` where PATH is `$XDG_DATA_HOME/opencode/worktree/<40 or 64 hex digits>/NAME` (default data directory `~/.local/share`). A manual command matching this pattern also receives a populated checkout. Set `GIT_COW_NO_OPENCODE_SEED=1` to preserve the empty checkout. Other layouts and plugins may use a different command.

### Codex exception

The shim recognizes the exact `--detach --no-checkout PATH FULL_OID` form under `$CODEX_HOME/worktrees/<four hex digits>/<name>` (default `~/.codex`). It populates this worktree early with hooks disabled. Codex still runs its reset. This is a path and argument heuristic, so a manual command matching that pattern also gets a populated checkout. Set `GIT_COW_NO_CODEX_SEED=1` to preserve the empty checkout. Outside these two patterns, explicit `--no-checkout` calls use Git.

For this pattern only, an empty attributes file setting maps to /dev/null. An empty attr.tree override is omitted only if Git finds no underlying setting. Other configurations outside the recognized set retain stock behavior.

## Safety and removal

Use trusted, absolute PATH entries. The shim removes itself from Sprout's child PATH to avoid recursion. It executes the real Git for other operations and when Sprout is missing. It never retries a failed creation that could have already changed the repository. Use `GIT_COW_DISABLE=1 git worktree add ...` to bypass the shim for one command.

Run `git-cow uninstall` before `cargo uninstall git-cow`, then remove the shim directory from your profile. Existing worktrees remain standard Git worktrees.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
bash tests/smoke.sh
```

The integration suite uses a temporary HOME and a disposable repository. It checks staged and unstaged changes, paths with spaces, independent writes, detached and locked checkouts, empty checkouts, bypass, failures and uninstall. On macOS it requires positive APFS clone stats for all five optimized cases.

MIT licensed. git-sprout is a separate upstream executable.
