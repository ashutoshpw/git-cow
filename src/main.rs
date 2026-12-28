use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::{
        fs::{symlink, MetadataExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
};

fn executable(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn same(p: &Path, q: &Path) -> bool {
    match (fs::metadata(p), fs::metadata(q)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

// Only parse global options we understand. Never search arbitrary argument
// values for "worktree add" (e.g. a commit message or a config value).
fn worktree(args: &[OsString]) -> Option<usize> {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        match arg.to_str()? {
            "worktree" => return (args.get(i + 1)? == "add").then_some(i),
            "-C" | "-c" | "--git-dir" | "--work-tree" => i += 2,
            "--no-pager"
            | "-P"
            | "--no-optional-locks"
            | "--no-replace-objects"
            | "--literal-pathspecs" => i += 1,
            a if ["-C", "-c", "--git-dir=", "--work-tree=", "--config-env="]
                .iter()
                .any(|p| a.starts_with(p)) =>
            {
                i += 1
            }
            _ => return None,
        }
    }
    None
}

// Claude pins the parent repository in the environment. Inheriting these
// variables in Sprout's child reset can redirect it back to the source.
// Strip only a redundant binding to the current primary checkout.
fn safe_context(prefix: &[OsString]) -> bool {
    if [
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
    ]
    .iter()
    .any(|k| env::var_os(k).is_some())
        || prefix.iter().any(|a| {
            a.to_string_lossy().starts_with("--git-dir")
                || a.to_string_lossy().starts_with("--work-tree")
                || a.to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("core.worktree=")
        })
    {
        return false;
    }
    let vars = ["GIT_DIR", "GIT_COMMON_DIR", "GIT_WORK_TREE"];
    if vars.iter().all(|k| env::var_os(k).is_none()) {
        return true;
    }
    if prefix.iter().any(|a| a.to_string_lossy().starts_with("-C")) {
        return false;
    }
    let Ok(root) = env::current_dir() else {
        return false;
    };
    let git = root.join(".git");
    git.is_dir()
        && vars.iter().all(|k| {
            env::var_os(k).is_some_and(|p| {
                same(
                    Path::new(&p),
                    if *k == "GIT_WORK_TREE" { &root } else { &git },
                )
            })
        })
}

// Codex CLI registers a detached worktree then resets it to the same
// commit. Seed that checkout early, without running post-checkout.
// Never apply this to generic no-checkout or sparse worktrees.
fn codex_seed(tail: &[OsString]) -> bool {
    let [detach, empty, dest, oid] = tail else {
        return false;
    };
    if detach != "--detach"
        || empty != "--no-checkout"
        || env::var_os("GIT_COW_NO_CODEX_SEED").is_some()
    {
        return false;
    }
    let Some(home) = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
    else {
        return false;
    };
    let Ok(relative) = Path::new(dest).strip_prefix(home.join("worktrees")) else {
        return false;
    };
    let mut parts = relative.iter();
    let Some(id) = parts.next() else { return false };
    let hash = oid.to_string_lossy();
    id.len() == 4
        && id.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit)
        && parts.next().is_some_and(|name| name != "..")
        && parts.next().is_none()
        && matches!(hash.len(), 40 | 64)
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

// Codex passes -c attr.tree= to disable external attribute sources.
// Sprout 0.1.8 rejects even an empty value. Only omit it if Git confirms
// there is no underlying value. Otherwise leave the original request alone.
fn seed_args(real: &Path, args: &[OsString], i: usize) -> Option<Vec<OsString>> {
    let mut prefix = Vec::new();
    let mut empty_tree = false;
    let (pairs, rest) = args[..i].as_chunks::<2>();
    for pair in pairs {
        if pair[0] != "-c" {
            return None;
        }
        let value = match pair[1].to_str()? {
            "attr.tree=" => {
                empty_tree = true;
                continue;
            }
            "core.attributesFile=" => "core.attributesFile=/dev/null",
            v @ ("core.fsmonitor="
            | "core.hooksPath=/dev/null"
            | "safe.bareRepository=explicit") => v,
            _ => return None,
        };
        prefix.extend([OsString::from("-c"), value.into()]);
    }
    if !rest.is_empty() {
        return None;
    }
    if empty_tree {
        let check = Command::new(real)
            .args(&prefix)
            .args(["config", "--get", "attr.tree"])
            .output()
            .ok()?;
        if check.status.code() != Some(1) || !check.stderr.is_empty() {
            return None;
        }
    }
    prefix.extend(
        [
            "-c",
            "core.hooksPath=/dev/null",
            "sprout",
            "add",
            "--detach",
        ]
        .map(OsString::from),
    );
    prefix.extend_from_slice(&args[i + 4..]);
    Some(prefix)
}

fn opencode_seed(tail: &[OsString]) -> bool {
    let [empty, flag, branch, dest] = tail else {
        return false;
    };
    if empty != "--no-checkout" || flag != "-b" || env::var_os("GIT_COW_NO_OPENCODE_SEED").is_some()
    {
        return false;
    }
    let Some(data) = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
    else {
        return false;
    };
    let Ok(path) = Path::new(dest).strip_prefix(data.join("opencode/worktree")) else {
        return false;
    };
    let mut parts = path.iter();
    let (Some(project), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    matches!(project.len(), 40 | 64)
        && project.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit)
        && name != ".."
        && Path::new(branch) == Path::new("opencode").join(name)
}

fn run() -> io::Result<()> {
    let me = env::current_exe()?;
    let mut args = env::args_os();
    let name = args.next().unwrap_or_default();
    let mut args: Vec<_> = args.collect();
    let path = env::var_os("PATH").ok_or(io::Error::other("PATH missing"))?;
    let dirs: Vec<_> = env::split_paths(&path).collect();
    let find = |name: &str| {
        dirs.iter()
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(|p| executable(p) && !same(p, &me))
    };
    let real = find("git").ok_or(io::Error::other("no other git on PATH"))?;
    let sprout = find("git-sprout");
    if Path::new(&name).file_name() != Some(OsStr::new("git")) {
        let bin = PathBuf::from(env::var_os("HOME").ok_or(io::Error::other("HOME missing"))?)
            .join(".git-cow/bin");
        let shim = bin.join("git");
        match args.first().and_then(|a| a.to_str()) {
            Some("install") => {
                fs::create_dir_all(&bin)?;
                if fs::read_link(&shim).ok().as_ref() != Some(&me) {
                    symlink(&me, &shim)?;
                }
                println!("Add to your shell profile: export PATH=\"$HOME/.git-cow/bin:$PATH\"");
                if sprout.is_none() {
                    eprintln!("Install git-sprout to enable cloning.");
                }
            }
            Some("uninstall") => {
                if fs::read_link(&shim)? != me {
                    return Err(io::Error::other("refusing to remove unrelated link"));
                }
                fs::remove_file(shim)?;
            }
            Some("doctor") => {
                let active = dirs
                    .iter()
                    .map(|d| d.join("git"))
                    .find(|p| executable(p))
                    .is_some_and(|p| same(&p, &me));
                println!(
                    "git: {}\ngit-sprout: {:?}\nshim first: {}",
                    real.display(),
                    sprout,
                    active
                );
                if !active || sprout.is_none() {
                    return Err(io::Error::other("check PATH and installation"));
                }
            }
            Some("run") if args.len() > 1 => {
                if !same(&shim, &me) {
                    return Err(io::Error::other("run git-cow install first"));
                }
                let p = env::join_paths(std::iter::once(&bin).chain(dirs.iter()))
                    .map_err(io::Error::other)?;
                return Err(Command::new(&args[1])
                    .args(&args[2..])
                    .env("PATH", p)
                    .exec());
            }
            Some("--version") => println!("git-cow {}", env!("CARGO_PKG_VERSION")),
            _ => {
                println!("git-cow install | uninstall | doctor | run PROGRAM [ARGS...] | --version")
            }
        }
        return Ok(());
    }
    let mut cmd = Command::new(&real);
    if let Some(i) = worktree(&args).filter(|&i| {
        safe_context(&args[..i]) && sprout.is_some() && env::var_os("GIT_COW_DISABLE").is_none()
    }) {
        if i == 0 && opencode_seed(&args[2..]) {
            args.splice(
                ..3,
                ["-c", "core.hooksPath=/dev/null", "sprout", "add"].map(OsString::from),
            );
        } else if codex_seed(&args[i + 2..]) {
            let Some(seeded) = seed_args(&real, &args, i) else {
                return Err(cmd.args(&args).exec());
            };
            args = seeded;
        } else if args[i + 2..]
            .iter()
            .any(|a| a == "--no-checkout" || a == "-h" || a == "--help")
        {
            return Err(cmd.args(&args).exec());
        } else {
            args[i] = "sprout".into();
        }
        // Sprout itself invokes git worktree add. Remove our own entries,
        // including symlink aliases, for this process tree only.
        let clean = env::join_paths(dirs.iter().filter(|d| !same(&d.join("git"), &me)))
            .map_err(io::Error::other)?;
        cmd.env("PATH", clean)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_WORK_TREE");
    }
    Err(cmd.args(args).exec())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("git-cow: {e}");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn detect(s: &str) -> Option<usize> {
        worktree(&s.split_whitespace().map(OsString::from).collect::<Vec<_>>())
    }
    #[test]
    fn prefixes() {
        assert_eq!(
            detect("-C dir -c key=value worktree add -b branch dir"),
            Some(4)
        );
        assert_eq!(detect("--no-pager -Cdir worktree add"), Some(2));
    }
    #[test]
    fn unrelated() {
        for s in [
            "worktree remove add",
            "status",
            "commit -m worktree add",
            "-c worktree add",
            "--unknown worktree add",
            "-C",
        ] {
            assert_eq!(detect(s), None)
        }
    }
    #[test]
    fn generic_empty_checkout() {
        assert!(!codex_seed(
            &["--detach", "--no-checkout", "/tmp/test", "HEAD"].map(OsString::from)
        ));
    }
}
