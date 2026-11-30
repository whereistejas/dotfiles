//! The processes an actor's pi started. dnd's pi extension puts `DND_ACTOR=<actor id>` in pi's
//! environment, so everything pi runs inherits it.
//!
//! A [`Snapshot`] is `ps`'s view of the running processes, and [`Snapshot::of`] finds an actor's
//! in it: those whose environment carries its id, and everything under them or under its pi.
//! [`Processes`] takes snapshots and ends an actor's processes. It's best effort: macOS hides the
//! environment of its own binaries, such as `/bin/sleep`, so one of those that outlived the shell
//! that started it goes unfound.

use std::collections::BTreeSet;
use std::fmt::{self, Display, Formatter};
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::actor::ActorId;

use super::HostError;

/// A process id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Pid(u32);

impl From<u32> for Pid {
    fn from(pid: u32) -> Self {
        Self(pid)
    }
}

impl Display for Pid {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The processes running at one moment, as `ps -axww -E -o pid=,ppid=,command=` lists them,
/// without the daemon and its children.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    processes: Vec<Process>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    pid: Pid,
    parent: Pid,
    /// The ids in its `DND_ACTOR=` words. `ps` joins the arguments and the environment with
    /// spaces, so an argument that looks like one counts too.
    actors: Vec<ActorId>,
}

impl Snapshot {
    /// Parses `ps`'s lines, leaving out the process `own` and its children, so the daemon never
    /// finds itself, or its own `ps`, when it inherited an actor's id.
    pub fn parse(ps: &str, own: Pid) -> Self {
        let processes = ps
            .lines()
            .filter_map(Process::parse)
            .filter(|process| process.pid != own && process.parent != own)
            .collect();
        Self { processes }
    }
}

impl Snapshot {
    /// The processes the actor's pi started: those carrying its id, and everything under them or
    /// under `pi`, its pi's process, which itself isn't one of them.
    pub fn of(&self, actor: &ActorId, pi: Option<Pid>) -> BTreeSet<Pid> {
        let mut found: BTreeSet<Pid> = self
            .processes
            .iter()
            .filter(|process| process.actors.contains(actor))
            .map(|process| process.pid)
            .collect();

        let mut parents: Vec<Pid> = found.iter().copied().chain(pi).collect();
        while let Some(parent) = parents.pop() {
            for child in self
                .processes
                .iter()
                .filter(|process| process.parent == parent)
            {
                if found.insert(child.pid) {
                    parents.push(child.pid);
                }
            }
        }

        if let Some(pi) = pi {
            found.remove(&pi);
        }
        found
    }
}

impl Process {
    /// One line of `ps`: the pid, the parent's pid, then the command and its environment.
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let pid = words.next()?.parse().ok().map(Pid)?;
        let parent = words.next()?.parse().ok().map(Pid)?;
        let actors = words
            .filter_map(|word| word.strip_prefix(MARK))
            .filter_map(|id| id.parse().ok())
            .collect();

        Some(Self {
            pid,
            parent,
            actors,
        })
    }
}

/// The start of the word in a process's environment that names the actor it runs for.
const MARK: &str = "DND_ACTOR=";

/// Finds and ends actors' processes on this machine.
pub struct Processes {
    own: Pid,
}

impl Default for Processes {
    fn default() -> Self {
        Self {
            own: Pid(process::id()),
        }
    }
}

impl Processes {
    pub(super) fn snapshot(&self) -> Result<Snapshot, HostError> {
        let output = Command::new("ps")
            .args(["-axww", "-E", "-o", "pid=,ppid=,command="])
            .output()
            .map_err(|error| HostError(format!("ps didn't run: {error}")))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            return Err(HostError(format!("ps failed: {}", said.trim())));
        }

        Ok(Snapshot::parse(
            &String::from_utf8_lossy(&output.stdout),
            self.own,
        ))
    }

    /// Sends the actor's processes SIGTERM, then SIGKILL to those still there after [`GRACE`].
    /// Each signal goes only to the processes a fresh snapshot still finds, so a pid reused by
    /// another process is left alone.
    pub(super) fn kill(&self, actor: &ActorId, pi: Option<Pid>) -> Result<(), HostError> {
        let doomed = self.snapshot()?.of(actor, pi);
        if doomed.is_empty() {
            return Ok(());
        }
        let termed = signal("TERM", &doomed);

        let deadline = Instant::now() + GRACE;
        loop {
            thread::sleep(POLL);
            let left: BTreeSet<Pid> = self
                .snapshot()?
                .of(actor, pi)
                .intersection(&doomed)
                .copied()
                .collect();
            if left.is_empty() {
                return termed;
            }
            if Instant::now() >= deadline {
                return termed.and(signal("KILL", &left));
            }
        }
    }
}

/// Sends the signal to each process. `kill` still signals the rest when one is already gone.
fn signal(signal: &str, pids: &BTreeSet<Pid>) -> Result<(), HostError> {
    let output = Command::new("kill")
        .arg(format!("-{signal}"))
        .arg("--")
        .args(pids.iter().map(Pid::to_string))
        .stdout(Stdio::null())
        .output()
        .map_err(|error| HostError(format!("kill didn't run: {error}")))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(HostError(format!("kill -{signal} failed: {}", said.trim())));
    }
    Ok(())
}

/// How long a kill waits for the processes to end on SIGTERM.
const GRACE: Duration = Duration::from_secs(3);
/// How often a kill looks again whether they have.
const POLL: Duration = Duration::from_millis(100);

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant};

    use crate::actor::tests::id;

    use super::{Pid, Processes, Snapshot};

    /// Captured `ps -axww -E -o pid=,ppid=,command=` lines, with the environments cut short.
    /// Actor 1's pi is 100. It ran a shell (101, /bin/bash, environment hidden) that runs cargo
    /// (102), and rustc (103) under it; a python (200) and a /bin/sleep (201) it put in the
    /// background outlived their shell. Actor 2 runs node (300), whose child (301) quotes actor
    /// 1's id in an argument. The daemon (900) and its `ps` (901) inherited actor 1's id.
    fn ps() -> String {
        let one = id(1);
        let two = id(2);
        format!(
            "    1     0 /sbin/launchd\n\
             \x20 100     1 pi\n\
             \x20 101   100 /bin/bash -c cargo test\n\
             \x20 102   101 /Users/me/.cargo/bin/cargo test HOME=/Users/me DND_ACTOR={one} TERM=rex\n\
             \x20 103   102 /Users/me/.rustup/rustc --crate-name dnd\n\
             \x20 200     1 /opt/homebrew/bin/python3 -c import time HOME=/Users/me DND_ACTOR={one}\n\
             \x20 201     1 sleep 600\n\
             \x20 300     1 /opt/homebrew/bin/node build.js DND_ACTOR={two} HOME=/Users/me\n\
             \x20 301   300 grep DND_ACTOR={one} HOME=/Users/me DND_ACTOR={two}\n\
             \x20 900     1 /Users/me/.cargo/bin/dnd DND_ACTOR={one}\n\
             \x20 901   900 ps -axww -E -o pid=,ppid=,command= DND_ACTOR={one}\n"
        )
    }

    fn pids(pids: &[u32]) -> BTreeSet<Pid> {
        pids.iter().copied().map(Pid::from).collect()
    }

    #[test]
    fn an_actors_processes_carry_its_id_or_run_under_them_or_under_its_pi() {
        let snapshot = Snapshot::parse(&ps(), Pid::from(900));

        let cases = [
            (
                "with its pi",
                id(1),
                Some(Pid::from(100)),
                pids(&[101, 102, 103, 200, 301]),
            ),
            ("without its pi", id(1), None, pids(&[102, 103, 200, 301])),
            ("another actor", id(2), None, pids(&[300, 301])),
            (
                "an actor with none",
                id(3),
                Some(Pid::from(4242)),
                pids(&[]),
            ),
        ];

        for (case, actor, pi, expected) in cases {
            assert_eq!((case, snapshot.of(&actor, pi)), (case, expected));
        }
    }

    #[test]
    fn a_line_ps_could_not_have_written_is_skipped() {
        let ps = format!("  12 1 cargo DND_ACTOR={}\nnot a process\n  13\n", id(1));

        let snapshot = Snapshot::parse(&ps, Pid::from(900));

        assert_eq!(snapshot.of(&id(1), None), pids(&[12]));
    }

    #[test]
    fn a_kill_ends_what_runs_under_the_pi_and_leaves_the_pi() {
        let mut pi = Command::new("sh")
            .args(["-c", "sleep 60 & wait"])
            .spawn()
            .expect("sh starts");
        let pid = Pid::from(pi.id());
        let processes = Processes::default();
        let started = Instant::now();
        while processes
            .snapshot()
            .expect("ps runs")
            .of(&id(1), Some(pid))
            .is_empty()
        {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "sleep never started"
            );
            thread::sleep(Duration::from_millis(50));
        }

        processes
            .kill(&id(1), Some(pid))
            .expect("the kill goes through");

        let ended = Instant::now();
        let exit = loop {
            if let Some(exit) = pi.try_wait().expect("sh can be waited on") {
                break exit;
            }
            assert!(
                ended.elapsed() < Duration::from_secs(5),
                "sh still waits on sleep"
            );
            thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(exit.signal(), None, "sh was signalled itself");
        assert_eq!(
            processes.snapshot().expect("ps runs").of(&id(1), Some(pid)),
            pids(&[])
        );
    }
}
