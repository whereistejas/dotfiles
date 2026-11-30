//! Where actors' pis run: the terminals behind their [`Pane`]s.
//!
//! [`Terminals`] is the port the real [`Host`](crate::host::Host) launches and stops pis through;
//! [`rex::RexTerminals`] is its first adapter. Each adapter writes its panes under its own name
//! (`rex:…`) and refuses a pane another adapter wrote.
//!
//! ```text
//!   Host ──▶ Terminals ──▶ rex window new … -- pi --session …
//!                     └──▶ (nvim, …)
//! ```

pub mod rex;

use crate::actor::{Name, Pane};
use crate::host::{HostError, Launch};

pub trait Terminals {
    /// Starts a terminal that runs pi on the launch's session, beside `launch.near` if the
    /// adapter can place it there.
    fn launch(&mut self, launch: &Launch) -> Result<Pane, HostError>;

    /// Closes the terminal, ending its pi.
    fn stop(&mut self, pane: &Pane) -> Result<(), HostError>;

    /// Whether the terminal still runs its program. A closed terminal doesn't.
    fn alive(&self, pane: &Pane) -> Result<bool, HostError>;

    /// Moves the terminal of the actor called `name` beside `near`, its new parent's pane, after
    /// an adopt, or on its own when it became a root. A pane the adapter didn't write stays where
    /// it is.
    fn rehome(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError>;

    /// Labels the terminal with the actor's name, marked as a goblin of the parent whose pane is
    /// `near` or as a root. Launch and rehome label the terminals they touch the same way. A pane
    /// the adapter didn't write keeps its label.
    fn label(&mut self, pane: &Pane, name: &Name, near: Option<&Pane>) -> Result<(), HostError>;
}
