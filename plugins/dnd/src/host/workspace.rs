//! The jj workspaces actors own, as `scripts/agent-workspace` makes and removes them.
//!
//! [`Workspaces`] adds a sibling `<repo>-<name>` on the source's working-copy commit. In a Rust
//! repo it clones the source's `target/` (APFS clonefile: instant, no extra disk) and starts a
//! warm-up build in its own process group, so the actor doesn't wait minutes on a cold build.
//! Removing a workspace stops that group, forgets the workspace (its edits stay in its commit) and
//! deletes its folder.
//!
//! ```text
//!   repo/            ── add ──▶ repo-<name>/   target/ cloned, warm-up running
//!   repo-<name>/     ── remove ──▶ warm-up stopped, jj workspace forget, folder deleted
//! ```

use std::path::Path;

use crate::actor::{Name, Workspace};

use super::HostError;

/// The warm-up build `agent-workspace` runs.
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

    pub(super) fn add(&self, _from: &Path, _name: &Name) -> Result<Workspace, HostError> {
        todo!()
    }

    pub(super) fn remove(&self, _workspace: &Workspace) -> Result<(), HostError> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::actor::{Name, Workspace};
    use crate::host::tests::Scratch;

    use super::Workspaces;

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

    fn group_alive(pgid: &str) -> bool {
        Command::new("kill")
            .args(["-0", "--", &format!("-{pgid}")])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    }

    fn name(name: &str) -> Name {
        name.parse().expect("a valid name")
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
            .expect("the warm-up's pid is written");
        assert!(target.join("built").is_file());
        assert!(group_alive(&pgid));

        workspaces
            .remove(&workspace)
            .expect("the workspace is removed");

        assert!(!group_alive(&pgid));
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
            jj(&repo, &["log", "--no-graph", "-r", "files(edit)", "-T", "commit_id"]),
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
        };

        let removed = Workspaces::new("false").remove(&workspace);

        assert!(removed.is_err());
        assert!(repo.is_dir());
        assert_eq!(workspace_names(&repo), ["default"]);
    }
}
