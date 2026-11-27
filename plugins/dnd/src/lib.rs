//! Types for `dnd`, the orchestrator of pi actors.
//!
//! - [`actor`]: an [`actor::Actor`] is a pi session, its nvim server and its folder, and its one
//!   edge in the supervision tree.
//! - [`message`]: the [`message::Envelope`]s the daemon routes between actors and the user.
//! - [`command`]: what a client asks the daemon to do.
//! - [`wire`]: the lines on the daemon's socket that carry commands, messages and pi's events.
//!
//! ```text
//!  servery.nvim ─┐                       ┌─ pi (Orc) ── nvim ── folder
//!  dnd CLI ──────┼── dnd.sock ── daemon ─┼─ pi (goblin) ── nvim ── jj workspace
//!                │                       └─ pi (goblin) ── nvim ── borrowed folder
//!  pi ───────────┘
//! ```

pub mod actor;
pub mod command;
pub mod message;
pub mod wire;
