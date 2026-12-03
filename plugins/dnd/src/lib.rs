//! `dnd`, the orchestrator of pi actors. The `dnd` binary is the daemon and nothing else: its
//! clients, pi and anything that sends a command for the user, talk to it only over its socket.
//!
//! - [`actor`]: an [`actor::Actor`] is a pi session, the pane its terminal runs in and its folder, and its one
//!   edge in the supervision tree.
//! - [`golem`]: what makes an actor a golem: its maker, model, prompt and schedule.
//! - [`message`]: the [`message::Envelope`]s the daemon routes between actors and the user.
//! - [`command`]: what a client asks the daemon to do.
//! - [`wire`]: the lines on the daemon's socket that carry commands, messages and pi's events.
//! - [`daemon`]: the registry and the rules that change it, acting through a [`host::Host`].
//! - [`host`]: the trait behind which the daemon reaches jj, terminals and connected pis, and
//!   [`host::local::LocalHost`], the one the binary runs with.
//! - [`store`]: the port, and its adapters, that keep the daemon's state across restarts.
//! - [`terminal`]: the port, and its Rex adapter, that run actors' pis in Rex blocks.
//! - [`server`]: the socket the binary serves, its connections and the lines on them.
//!
//! ```text
//!  user ─┐                       ┌─ pi (Orc) ── pane ── folder
//!        ├── dnd.sock ── daemon ─┼─ pi (goblin) ── pane ── jj workspace
//!  pi ───┘                       └─ pi (goblin) ── pane ── borrowed folder
//! ```

pub mod actor;
pub mod command;
pub mod daemon;
pub mod golem;
pub mod host;
pub mod message;
pub mod server;
pub mod store;
pub mod terminal;
pub mod wire;

#[cfg(test)]
mod test_helpers;
