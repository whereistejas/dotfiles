//! The `dnd` daemon: opens its store, picks up the state it saved, and serves its socket.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dnd::daemon::Daemon;
use dnd::host::local::LocalHost;
use dnd::host::session::Sessions;
use dnd::host::workspace::{WARM_UP, Workspaces};
use dnd::server::{self, Server};
use dnd::store::Store;
use dnd::store::sqlite::SqliteStore;
use dnd::terminal::rex::RexTerminals;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dnd: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("HOME isn't set")?);
    let socket = env::var_os("DND_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/state/dnd/dnd.sock"));
    let state = socket.parent().ok_or("the socket has no folder")?;
    fs::create_dir_all(state)?;

    let store = SqliteStore::open(&state.join("dnd.db"))?;
    let saved = store.load()?;
    let rex = env::var_os("DND_REX").map_or_else(|| PathBuf::from("rex"), PathBuf::from);
    let host = LocalHost::new(
        RexTerminals::new(rex, launch_env(&socket, |name| env::var_os(name))),
        Workspaces::new(WARM_UP),
        Sessions::new(home.join(".pi/agent/sessions")),
    );
    let daemon = Daemon::restart(host, saved);

    let listener = bind(&socket)?;
    eprintln!("dnd: listening on {}", socket.display());
    server::serve(listener, Server::new(daemon, store));
    Ok(())
}

/// The variables a launched pi gets from the daemon's own environment, as Rex gives a pane the Rex
/// server's: a TLS proxy's certificate, without which pi can't reach its API.
const PASSED: [&str; 1] = ["NODE_EXTRA_CA_CERTS"];

/// The environment of a launched pi: the daemon's socket, then each of [`PASSED`] that `var` has.
fn launch_env(socket: &Path, var: impl Fn(&str) -> Option<OsString>) -> Vec<(OsString, OsString)> {
    let passed = PASSED
        .into_iter()
        .filter_map(|name| var(name).map(|value| (OsString::from(name), value)));
    [(OsString::from("DND_SOCKET"), socket.as_os_str().to_owned())]
        .into_iter()
        .chain(passed)
        .collect()
}

/// Binds the socket, removing a stale one that nothing answers on.
fn bind(socket: &Path) -> Result<UnixListener, Box<dyn Error>> {
    match UnixStream::connect(socket) {
        Ok(_) => return Err("dnd is already running".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => fs::remove_file(socket)?,
    }
    Ok(UnixListener::bind(socket)?)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use super::launch_env;

    #[test]
    fn a_launched_pi_gets_the_socket_then_each_passed_variable_the_daemon_has() {
        let cases = [
            (
                "set",
                Some("/ca.pem"),
                vec![("NODE_EXTRA_CA_CERTS", "/ca.pem")],
            ),
            ("unset", None, vec![]),
        ];

        for (case, certificates, passed) in cases {
            let var = |name: &str| {
                (name == "NODE_EXTRA_CA_CERTS")
                    .then_some(certificates)
                    .flatten()
                    .map(OsString::from)
            };
            let expected: Vec<(OsString, OsString)> = [("DND_SOCKET", "/s/dnd.sock")]
                .into_iter()
                .chain(passed)
                .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                .collect();

            assert_eq!(
                (case, launch_env(Path::new("/s/dnd.sock"), var)),
                (case, expected)
            );
        }
    }
}
