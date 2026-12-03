# dnd

The orchestrator for pi actors: each actor is a pi session, the Rex block its terminal runs in,
and optionally a jj workspace it owns. A daemon owns the registry of actors and routes the messages
between them. The `dnd` binary is only the daemon: pi, through the `dnd` extension, and anything
that sends a command for the user (such as the extension's `/dnd forget`) are its clients, and
talk to it over its socket. The crate holds
the types, the daemon core (`Daemon`), tested against a fake `Host`, the `Store` port with its
SQLite adapter, the `Terminals` port with its Rex adapter, `LocalHost`, the real `Host`, and the
socket server (`server.rs`) that `src/main.rs` runs.

## Running it

The daemon runs as the launchd agent `config/launchd/xyz.whereistejas.dnd.plist`, linked into
`~/Library/LaunchAgents/`. It runs `~/.cargo/bin/dnd`, so install a change with
`cargo install --path plugins/dnd --locked` and restart it with
`launchctl kickstart -k gui/$(id -u)/xyz.whereistejas.dnd`. It logs to
`~/.local/state/dnd/dnd.log`, and first sources `~/.config/dnd/env` if that exists.
`cargo run --release` from this folder starts a daemon in the foreground instead, logging to
stderr.

- The socket is `$DND_SOCKET`, else `~/.local/state/dnd/dnd.sock`, and the database is `dnd.db`
  beside it. A second daemon on the same socket exits with "dnd is already running"; a stale
  socket file that nothing answers on is removed.
- Sessions live in `~/.pi/agent/sessions`. Rex is `$DND_REX`, else `rex` on `PATH`. A new Rust
  workspace runs the warm-up build `WARM_UP` (`src/host/workspace.rs`).
- Closing an actor keeps it in the registry, closed, until `forget` drops it. Closing one that
  owns a workspace records the jj changes its working copy sat on (its own change, or its parents
  when jj abandons an empty one) before removing it, and resuming it adds the workspace back in
  the same folder on them, with the same warm-up.
  A close goes through its whole subtree whatever the host says, and refuses at the end naming
  each actor it couldn't close cleanly: one whose pane didn't stop stays live (a retry closes it)
  and keeps its workspace, one whose workspace couldn't be removed closes with the workspace not
  marked removed, so a resume launches in the folder that's still there.
  Removing a workspace refuses a folder that isn't the sibling `<source>-<name>` of its source repo.
- `list` takes optional filters, all ANDed (`Filter` in `src/command.rs`): `cwd` (an actor's
  folder, or its workspace's source repo, is that folder or under it), `name` (a glob with `*`
  and `?`), `status` (`live`, `running`, `idle`, `dead`) and `under` (an actor's subtree).
- A golem is the third kind of actor: a read-only pi with a locked model that runs one prompt
  on a schedule the daemon keeps, until its deadline or its maker's end. Its design is in
  `../pi-dnd/SPEC.md` under Golems. Its data is `Supervision::Golem` (`src/golem.rs`: maker,
  model, prompt and schedule, saved with the actor), and its parent is its maker, so the maker's
  `close` and `list --under` reach it. The daemon's clock is the host's: `Daemon::wake` ticks
  the golems that fell due and closes those past their deadline, and `serve` calls
  `Server::wake` when `Server::until_wake` has passed, so a quiet daemon sleeps (at most 60 s,
  at least 1 s). A golem's settle goes to its maker as `Body::Tick`, and its death tells nobody.
- Rex gives a pane the Rex server's environment, not the daemon's, so a launched pi gets
  `DND_SOCKET` and each variable in `PASSED` (`src/main.rs`) the daemon has, such as
  `NODE_EXTRA_CA_CERTS`. Set them in `~/.config/dnd/env`, or start a foreground daemon from a
  shell that has them.

The shared rules (tests first, code hygiene, commits) are in `../CLAUDE.md`, and the Rust rules in
the global `AGENTS.md`. This file adds what is specific to dnd.

## Tests

Run `cargo test` from this folder. Each module keeps its tests in a `#[cfg(test)] mod tests` at
its end.

- A feature lands in two commits. The first holds its tests and the types, traits and signatures
  they need, with `todo!()` bodies, and every new test fails at a `todo!()`. The second holds the
  implementation.
- `Daemon` reaches the world only through `Host`. Its tests use `FakeHost` in `daemon.rs`,
  which records the calls, and assert on those. Its clock stands at the epoch until a test
  `advance`s it, which is how the golem tests make a tick fall due.
- `Host`, `Store` and `Terminals` are ports with adapters, so a new backend (a database) is a
  new adapter, not a change to `Daemon`. A pane is a Rex block, and Rex is the only terminal:
  another one would change `Pane` too, not just add an adapter. Every `Store` adapter runs
  the contract tests in `store.rs`: add it to `adapters()` there. A `Terminals` adapter tests its
  pure parts (the arguments it builds, the output it parses), not the program it drives.
- `Server` handles events, not sockets: its tests feed it `Event`s with a fake `Peer` per
  connection, against `FakeHost` and `SqliteStore::in_memory()`. Only `serve` touches a socket.
- `LocalHost`'s parts test against the real thing in a throwaway folder (`Scratch` in `host.rs`,
  removed on drop): jj repos made with `jj git init`, session files written by hand. Their
  warm-up build is injected (`sleep 60`, `false`), never a real cargo build.
- Formats dnd doesn't own (`ps`, pi's sessions, Rex) have `#[ignore]`d contract tests that check
  our parsers against the real tools: run them with `cargo test -- --ignored`. They only read:
  `ps` through a short-lived python it starts, pi's newest session under `~/.pi/agent/sessions`
  (copied to a `Scratch` folder before anything is written), Rex through its read-only commands
  and ids it has no block for. They need `ps`, Homebrew's `python3`, a session file and a running
  `rex` (`$DND_REX`, else `PATH`), and fail saying so when one is missing.

- A test states one invariant, and its name says it as a sentence:
  `only_a_request_gets_a_reply`, `only_a_supervised_actor_reports`.
- Table-drive related cases, and compare a tuple that includes the case's input so a failure
  names it: `assert_eq!((input, observed), (input, expected))`.
- Tests set only what they exercise and reuse the shared builders in `src/test_helpers.rs`
  (`#[cfg(test)]`): `id`, `actor`, `goblin_of`, `golem_of`, `name`, `pane`, `answered`. Import
  them by name. A builder only one module needs stays in that module's `tests`.

## Types

- Parse, don't validate. Strings and paths from outside (the socket, pi, Rex) become types
  through `FromStr` or `TryFrom`, once, at the boundary: `Name`, `SessionFile`, `Model`.
- A type with rules keeps its fields private, and its constructors are the rules: an `Envelope`
  can only be made by `Envelope::address`, `reply_to`, `report`, `down` or `notice` (and, inside
the crate, rebuilt by a store through `Envelope::stored`). A plain
  record with no rules has public fields and no methods: `Caps`, `Workspace`.
- A struct whose fields constrain each other is an enum. When one field decides which others mean
  anything, or can be computed from them, give each variant only its own fields and derive the
  rest with a method. Signs: an `unreachable!` on a combination of fields, a `bool` or `Option`
  that switches other fields on, parallel maps keyed by one id.
- Match enums exhaustively. On non-enum inputs, an unknown value must not silently map to a real
  variant.
- Keep visibility as narrow as callers need. Do not widen it for tests.

## Style

Borrowed from another project's `CLAUDE.md`, on top of the global Rust rules.

- Split inherent impl blocks by concern (construction, parsing, querying, mutation); keep trait
  impls separate and avoid gratuitous one-method blocks.
- Imports go at module scope, including tests. After `super`, a last group imports through
  `self`.
- Import a module's own submodules through `self::`, never through `crate::` and the module's own
  path.
- Re-export only at a crate boundary; otherwise import items from their defining module.
- Derive `Default` for natural empty values rather than defining `NONE` constants.
- A module's `//!` doc tells a reader what the module is for and how its types work together,
  with intra-doc links, and changes with them. Draw a diagram only for what prose can't show at a
  glance: a path with an order (a message through the daemon), a tree (actors), a state machine
  (`Status`). Don't draw what the prose already lists: if every arrow leaves the same box, it's a
  list, so write the sentence instead.
- A module with a folder lives in `<name>/mod.rs`; leaf modules use `<name>.rs`.
- Order module declarations, the test module, then crate-boundary re-exports, separated by blank
  lines.
- Explain non-obvious dependencies and features. Test-only dependencies go in
  `[dev-dependencies]`. Commit `Cargo.lock`.
