//! The jj workspaces actors own.
//!
//! [`Workspaces`] adds a sibling `<repo>-<name>` on the source's working-copy commit. In a Rust
//! repo it clones the source's `target/` (APFS clonefile: instant, no extra disk) and starts a
//! warm-up build in its own process group, so the actor doesn't wait minutes on a cold build.
//! Removing a workspace first refuses a folder that isn't such a sibling of its source, then stops
//! the warm-up group, updates the workspace if it went stale, forgets it (its edits stay in its
//! commit), deletes its folder and says which changes its working copy sat on; restoring adds it
//! back in the same folder on those changes, with the same warm-up.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::actor::{ChangeId, Name, Workspace};

use super::{Failure, HostError, output, send, wait_out};

/// The warm-up build a new Rust workspace runs.
pub const WARM_UP: &str =
    "cargo clippy --workspace --all-targets --locked && cargo test --workspace --no-run --locked";

pub struct Workspaces {
    /// A shell command, run in a new Rust workspace.
    warm_up: String,
}

impl Workspaces {
    pub fn new(warm_up: impl Into<String>) -> Self {
        Self {
            warm_up: warm_up.into(),
        }
    }

    pub(super) fn add(&self, from: &Path, name: &Name) -> Result<Workspace, HostError> {
        let source = PathBuf::from(run("jj", from, ["root"])?.trim_end());
        let dir = sibling(&source, name);

        // Run from `from`, so jj snapshots its working copy first and `@` is that commit.
        self.add_on(from, &source, &dir, name, &["@"])?;
        Ok(Workspace {
            dir,
            source,
            removed: None,
        })
    }

    /// Adds back a workspace [`remove`](Self::remove) removed, in its folder, on the changes it
    /// returned.
    pub(super) fn restore(
        &self,
        workspace: &Workspace,
        name: &Name,
        on: &[ChangeId],
    ) -> Result<(), HostError> {
        let on: Vec<&str> = on.iter().map(ChangeId::as_str).collect();
        self.add_on(
            &workspace.source,
            &workspace.source,
            &workspace.dir,
            name,
            &on,
        )
    }

    /// Adds the workspace `name` in `dir`, with jj run in `from`, on the `revisions`, and warms it
    /// up if `source` is a Rust project.
    fn add_on(
        &self,
        from: &Path,
        source: &Path,
        dir: &Path,
        name: &Name,
        revisions: &[&str],
    ) -> Result<(), HostError> {
        if dir.exists() {
            return Err(HostError(format!("{} already exists", dir.display())));
        }

        let name = name.to_string();
        let mut args = vec![
            OsStr::new("workspace"),
            OsStr::new("add"),
            OsStr::new("--colocate"),
            OsStr::new("--name"),
            OsStr::new(&name),
        ];
        for revision in revisions {
            args.extend([OsStr::new("-r"), OsStr::new(revision)]);
        }
        args.push(dir.as_os_str());
        run("jj", from, args)?;

        if source.join("Cargo.toml").is_file() {
            self.warm_up(source, dir)?;
        }
        Ok(())
    }

    pub(super) fn remove(&self, workspace: &Workspace) -> Result<Vec<ChangeId>, HostError> {
        let dir = fs::canonicalize(&workspace.dir)
            .map_err(|error| HostError::io(&workspace.dir, error))?;
        let source = fs::canonicalize(&workspace.source)
            .map_err(|error| HostError::io(&workspace.source, error))?;
        if !is_sibling(&dir, &source) {
            return Err(HostError(format!(
                "{} isn't a sibling of {}, so it isn't a workspace dnd made",
                dir.display(),
                source.display()
            )));
        }

        let listed = run(
            "jj",
            &dir,
            [
                "workspace",
                "list",
                "--ignore-working-copy",
                "-T",
                r#"name ++ "\t" ++ root ++ "\n""#,
            ],
        )?;
        let name = listed
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(_, root)| Path::new(root) == dir)
            .map(|(name, _)| name)
            .ok_or_else(|| HostError(format!("{} isn't a jj workspace", dir.display())))?;
        if name == DEFAULT {
            return Err(HostError(format!(
                "{} is the repo's default workspace",
                dir.display()
            )));
        }

        stop_warm_up(&dir)?;
        // A workspace whose commits another workspace rewrote is stale, and jj refuses to snapshot
        // it until it's updated. Forgetting from inside it then snapshots its last edits into its
        // commit first.
        run("jj", &dir, ["workspace", "update-stale"])?;
        // Forgetting abandons a working-copy commit with no changes and no description, so its
        // parents are what it sat on.
        let kept = run(
            "jj",
            &dir,
            [
                "log",
                "--no-graph",
                "-r",
                "@",
                "-T",
                r#"if(empty && description == "", parents.map(|p| p.change_id()).join("\n"), change_id) ++ "\n""#,
            ],
        )?;
        let on = kept
            .lines()
            .map(|id| {
                id.parse()
                    .map_err(|error| HostError(format!("jj printed {error}")))
            })
            .collect::<Result<Vec<ChangeId>, HostError>>()?;
        run("jj", &dir, ["workspace", "forget", name])?;
        fs::remove_dir_all(&dir).map_err(|error| HostError::io(&dir, error))?;
        Ok(on)
    }
}

impl Workspaces {
    /// Clones the source's `target/` into the new workspace and starts the warm-up build there,
    /// in a process group of its own so removal can stop cargo and every rustc under it.
    fn warm_up(&self, source: &Path, dir: &Path) -> Result<(), HostError> {
        let target = dir.join(TARGET);
        let built = source.join(TARGET);
        if built.is_dir() {
            run(
                "cp",
                dir,
                [
                    OsStr::new("-c"),
                    OsStr::new("-R"),
                    built.as_os_str(),
                    target.as_os_str(),
                ],
            )?;
        } else {
            fs::create_dir(&target).map_err(|error| HostError::io(&target, error))?;
        }

        let log_path = target.join(LOG);
        let log = File::create(&log_path).map_err(|error| HostError::io(&log_path, error))?;
        let stdout = log
            .try_clone()
            .map_err(|error| HostError::io(&log_path, error))?;
        let mut build = Command::new("sh")
            .args(["-c", &self.warm_up])
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(log)
            .process_group(0)
            .spawn()
            .map_err(|error| HostError(format!("the warm-up didn't start: {error}")))?;

        let pid_path = target.join(PID);
        fs::write(&pid_path, build.id().to_string())
            .map_err(|error| HostError::io(&pid_path, error))?;
        // The daemon outlives the build: reap it, or its zombie keeps the group alive for removal.
        thread::spawn(move || build.wait());
        Ok(())
    }
}

const DEFAULT: &str = "default";
const TARGET: &str = "target";
const PID: &str = "agent-warmup.pid";
const LOG: &str = "agent-warmup.log";

/// How long removal waits for a warm-up to stop on SIGTERM before it kills it.
const GRACE: Duration = Duration::from_secs(10);
/// How often removal looks again whether it has.
const POLL: Duration = Duration::from_millis(200);

/// `<repo>-<name>`, beside the repo.
fn sibling(source: &Path, name: &Name) -> PathBuf {
    let mut dir = source.as_os_str().to_owned();
    dir.push(format!("-{name}"));
    PathBuf::from(dir)
}

/// Whether `dir` is `<source>-<something>` beside `source`, which is where [`sibling`] puts the
/// workspaces dnd adds. Both paths are canonical.
fn is_sibling(dir: &Path, source: &Path) -> bool {
    let (Some(dir_name), Some(source_name)) = (dir.file_name(), source.file_name()) else {
        return false;
    };
    let dir_name = dir_name.to_string_lossy();
    let prefix = format!("{}-", source_name.to_string_lossy());

    dir.parent() == source.parent()
        && dir_name.len() > prefix.len()
        && dir_name.starts_with(&prefix)
}

/// Stops the workspace's warm-up build, if it started one and it still runs.
fn stop_warm_up(dir: &Path) -> Result<(), HostError> {
    let pid_path = dir.join(TARGET).join(PID);
    let group = match fs::read_to_string(&pid_path) {
        Ok(pid) => pid
            .trim()
            .parse()
            .map_err(|error| HostError(format!("{} holds no pid: {error}", pid_path.display())))?,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(HostError::io(&pid_path, error)),
    };

    if !signal("TERM", group)? {
        return Ok(());
    }
    let alive = wait_out(GRACE, POLL, || Ok(signal("0", group)?.then_some(())))?;
    if alive.is_some() {
        signal("KILL", group)?;
    }
    Ok(())
}

/// Sends the signal to the process group led by `group`, and says whether the group was there to
/// get it.
fn signal(signal: &str, group: u32) -> Result<bool, HostError> {
    match send(signal, [format!("-{group}")]) {
        Ok(()) => Ok(true),
        Err(Failure::Said(..)) => Ok(false),
        Err(failure) => Err(failure.into()),
    }
}

/// Runs the program in `cwd` and returns what it printed, or what it said on failing.
fn run(
    program: &str,
    cwd: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> Result<String, HostError> {
    let stdout = output(Command::new(program).args(args).current_dir(cwd))?;
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use crate::actor::{ChangeId, Workspace};
    use crate::host::tests::Scratch;
    use crate::test_helpers::name;

    use super::{Workspaces, signal};

    /// A jj repo at `<scratch>/repo`, with `files` left uncommitted in its working copy.
    fn repo(scratch: &Scratch, files: &[&str]) -> PathBuf {
        let repo = scratch.path().join("repo");
        fs::create_dir(&repo).expect("the scratch folder is writable");
        jj(&repo, &["git", "init"]);
        for file in files {
            let path = repo.join(file);
            fs::create_dir_all(path.parent().expect("a file has a folder"))
                .expect("the repo is writable");
            fs::write(path, "").expect("the repo is writable");
        }
        repo
    }

    fn jj(cwd: &Path, args: &[&str]) -> String {
        let output = Command::new("jj")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("jj runs");
        assert!(
            output.status.success(),
            "jj {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("jj prints UTF-8")
    }

    fn workspace_names(repo: &Path) -> Vec<String> {
        jj(repo, &["workspace", "list", "-T", "name ++ \"\\n\""])
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn group_alive(pgid: u32) -> bool {
        signal("0", pgid).expect("kill runs")
    }

    #[test]
    fn a_new_workspace_is_a_sibling_on_its_sources_working_copy() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &["uncommitted"]);

        let workspace = Workspaces::new("false")
            .add(&repo, &name("goblin"))
            .expect("the workspace is added");

        let dir = scratch.path().join("repo-goblin");
        assert_eq!(
            workspace,
            Workspace {
                dir: dir.clone(),
                source: repo.clone(),
                removed: None,
            }
        );
        assert!(dir.join("uncommitted").is_file());
        assert!(!dir.join("target").exists());
        assert_eq!(workspace_names(&repo), ["default", "goblin"]);
    }

    #[test]
    fn a_workspace_is_added_from_a_folder_inside_its_source() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &["plugins/dnd/lib.rs"]);

        let workspace = Workspaces::new("false")
            .add(&repo.join("plugins/dnd"), &name("goblin"))
            .expect("the workspace is added");

        assert_eq!(
            (workspace.dir, workspace.source),
            (scratch.path().join("repo-goblin"), repo)
        );
    }

    #[test]
    fn a_workspace_is_not_added_over_an_existing_folder() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &[]);
        let taken = scratch.path().join("repo-goblin");
        fs::create_dir(&taken).expect("the scratch folder is writable");

        let added = Workspaces::new("false").add(&repo, &name("goblin"));

        assert!(added.is_err());
        assert_eq!(workspace_names(&repo), ["default"]);
    }

    #[test]
    fn a_rust_workspace_gets_a_clone_of_target_and_a_warm_up_that_removal_stops() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &["Cargo.toml"]);
        fs::create_dir(repo.join("target")).expect("the repo is writable");
        fs::write(repo.join("target/built"), "").expect("the repo is writable");
        let workspaces = Workspaces::new("sleep 60");

        let workspace = workspaces
            .add(&repo, &name("goblin"))
            .expect("the workspace is added");

        let target = workspace.dir.join("target");
        let pgid = fs::read_to_string(target.join("agent-warmup.pid"))
            .expect("the warm-up's pid is written")
            .parse()
            .expect("the pid file holds a pid");
        assert!(target.join("built").is_file());
        assert!(group_alive(pgid));

        workspaces
            .remove(&workspace)
            .expect("the workspace is removed");

        assert!(!group_alive(pgid));
        assert!(!workspace.dir.exists());
        assert_eq!(workspace_names(&repo), ["default"]);
    }

    #[test]
    fn removing_a_workspace_keeps_its_edits_in_its_commit_and_deletes_its_folder() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &[]);
        let workspaces = Workspaces::new("false");
        let workspace = workspaces
            .add(&repo, &name("goblin"))
            .expect("the workspace is added");
        fs::write(workspace.dir.join("edit"), "").expect("the workspace is writable");

        workspaces
            .remove(&workspace)
            .expect("the workspace is removed");

        assert!(!workspace.dir.exists());
        assert_eq!(workspace_names(&repo), ["default"]);
        assert_ne!(
            jj(
                &repo,
                &["log", "--no-graph", "-r", "files(edit)", "-T", "commit_id"]
            ),
            ""
        );
    }

    #[test]
    fn a_stale_workspace_is_removed_and_its_commits_stay() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &[]);
        let workspaces = Workspaces::new("false");
        let workspace = workspaces
            .add(&repo, &name("goblin"))
            .expect("the workspace is added");
        fs::write(workspace.dir.join("work"), "").expect("the workspace is writable");
        jj(&workspace.dir, &["commit", "-m", "work"]);

        // Snapshotting an edit rewrites the source's working-copy commit, so the goblin's commits
        // are rebased onto it, and its workspace, whose files are on the old ones, goes stale.
        fs::write(repo.join("rewrite"), "").expect("the repo is writable");
        jj(&repo, &["status"]);

        workspaces
            .remove(&workspace)
            .expect("the stale workspace is removed");

        assert!(!workspace.dir.exists());
        assert_eq!(workspace_names(&repo), ["default"]);
        assert_ne!(
            jj(
                &repo,
                &["log", "--no-graph", "-r", "files(work)", "-T", "commit_id"]
            ),
            ""
        );
    }

    #[test]
    fn the_default_workspace_is_never_removed() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &[]);
        let workspace = Workspace {
            dir: repo.clone(),
            source: repo.clone(),
            removed: None,
        };

        let removed = Workspaces::new("false").remove(&workspace);

        assert!(removed.is_err());
        assert!(repo.is_dir());
        assert_eq!(workspace_names(&repo), ["default"]);
    }

    #[test]
    fn a_workspace_that_is_not_a_sibling_of_its_source_is_never_removed() {
        let cases = [
            ("in another folder", "elsewhere/repo-goblin"),
            ("beside it under another name", "other-goblin"),
            ("beside it with no name after the dash", "repo-"),
            ("inside it", "repo/repo-goblin"),
        ];

        for (case, at) in cases {
            let scratch = Scratch::new();
            let repo = repo(&scratch, &[]);
            let dir = scratch.path().join(at);
            fs::create_dir_all(dir.parent().expect("a path has a folder"))
                .expect("the scratch folder is writable");
            jj(
                &repo,
                &[
                    "workspace",
                    "add",
                    "--name",
                    "goblin",
                    dir.to_str().expect("the scratch path is UTF-8"),
                ],
            );
            fs::write(dir.join("work"), "").expect("the workspace is writable");
            let workspace = Workspace {
                dir: dir.clone(),
                source: repo.clone(),
                removed: None,
            };

            let removed = Workspaces::new("false").remove(&workspace);

            assert!(removed.is_err(), "{case}");
            assert!(dir.join("work").is_file(), "{case}");
            assert_eq!(
                (case, workspace_names(&repo)),
                (case, ["default", "goblin"].map(str::to_owned).to_vec())
            );
        }
    }

    fn change_ids(repo: &Path, revset: &str) -> Vec<ChangeId> {
        jj(
            repo,
            &[
                "log",
                "--no-graph",
                "-r",
                revset,
                "-T",
                "change_id ++ \"\\n\"",
            ],
        )
        .lines()
        .map(|line| line.parse().expect("jj prints change ids"))
        .collect()
    }

    #[test]
    fn removal_says_the_change_the_working_copy_sat_on_or_its_parent_when_jj_drops_it() {
        let cases = [("uncommitted edits", false), ("committed work", true)];

        for (case, commits) in cases {
            let scratch = Scratch::new();
            let repo = repo(&scratch, &[]);
            let workspaces = Workspaces::new("false");
            let workspace = workspaces
                .add(&repo, &name("goblin"))
                .expect("the workspace is added");
            fs::write(workspace.dir.join("work"), "").expect("the workspace is writable");
            if commits {
                jj(&workspace.dir, &["commit", "-m", "work"]);
            }
            let kept = change_ids(&workspace.dir, if commits { "@-" } else { "@" });

            let on = workspaces
                .remove(&workspace)
                .expect("the workspace is removed");

            assert_eq!((case, &on), (case, &kept));
            assert_eq!((case, change_ids(&repo, on[0].as_str())), (case, kept));
        }
    }

    #[test]
    fn a_removed_workspace_is_added_back_in_its_folder_on_its_changes() {
        let scratch = Scratch::new();
        let repo = repo(&scratch, &[]);
        let workspaces = Workspaces::new("false");
        let workspace = workspaces
            .add(&repo, &name("goblin"))
            .expect("the workspace is added");
        fs::write(workspace.dir.join("work"), "").expect("the workspace is writable");
        jj(&workspace.dir, &["commit", "-m", "work"]);
        let on = workspaces
            .remove(&workspace)
            .expect("the workspace is removed");

        workspaces
            .restore(&workspace, &name("goblin"), &on)
            .expect("the workspace is added back");

        assert!(workspace.dir.join("work").is_file());
        assert_eq!(workspace_names(&repo), ["default", "goblin"]);
        assert_eq!(change_ids(&workspace.dir, "@-"), on);
    }
}
