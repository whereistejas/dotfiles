//! Where actors' pis run: the terminals behind their [`Pane`]s.
//!
//! [`Terminals`] is the port the real [`Host`](crate::host::Host) launches and stops pis through;
//! [`rex::RexTerminals`] is its first adapter. Each adapter writes its panes under its own name
//! (`rex:…`) and refuses a pane another adapter wrote.
//!
//! ```text
//!   Host ──▶ Terminals ──▶ rex run … -- pi --session …
//!                     └──▶ (nvim, …)
//! ```

pub mod rex;

use crate::actor::Pane;
use crate::host::{HostError, Launch};

pub trait Terminals {
    /// Starts a terminal that runs pi on the launch's session, beside `launch.near` if the
    /// adapter can place it there.
    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError>;

    /// Closes the terminal, ending its pi.
    fn stop(&mut self, pane: &Pane) -> Result<(), HostError>;

    /// Whether the terminal still runs its program.
    fn alive(&self, pane: &Pane) -> Result<bool, HostError>;
}
