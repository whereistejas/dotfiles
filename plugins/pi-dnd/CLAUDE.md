# pi-dnd

Makes a pi session an actor of the dnd daemon (`../dnd/`): it says hello on the daemon's
socket, takes the messages the daemon delivers, reports how each run settled, works under
the caps its parent granted, and commands other actors through the `dnd` tool. `SPEC.md`
is the design. Update it in the same change when behaviour changes, and keep `wire.ts` in
step with `../dnd/src/wire.rs` and the types it uses.

The shared rules (tests first, code hygiene, commits) are in `../CLAUDE.md`.

pi loads `index.ts` through `jiti`, so there is no build step. Load only this extension
into a fresh pi with `pi --no-extensions --extension .`. `DND_SOCKET` points it at a socket
other than `~/.local/state/dnd/dnd.sock`, e.g. a fake daemon's.

## Tests

Run `node --test` with Node 22 (the nvm default, which pi runs on). `index.ts`, `fork.ts`
and `card.ts` import pi and stay out of the tests; every other module loads under plain
Node.

- `connection.test.ts` runs `connection.ts` against `fake-daemon.ts` on a temporary socket.
- `inbox.test.ts` and `tool.test.ts` use fakes of the pi API and of the session.
- `golem.ts` is the golem's own side as pure functions (its timeout, its locked model); `index.ts`
  wires them to pi's `agent_start`, `model_select` and `setActiveTools`, which no test drives.
  `policy.ts` holds a golem's read-only policy.
- What a fork keeps is in `forked.ts`, so `forked.test.ts` tests it on entries made by hand;
  `fork.ts` only reads and writes the session files.
- `policy.test.ts` makes throwaway jj repos and injects the runner, so it never calls
  `jj git push`.

## pi runtime

- Don't start timers, sockets or processes in the factory: some invocations load
  extensions without starting a session. Connect in `session_start` and stop in
  `session_shutdown`.
- Never make pi wait for the daemon: lines queue while it's away, and the `dnd` tool fails
  at once.

## Style

TypeScript uses tabs.
