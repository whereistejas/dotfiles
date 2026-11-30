# pi-mention

Adds `@` autocomplete for jj bookmarks and commits, merged with pi's file
completion, `@@` autocomplete for LSP symbols from the running Neovims,
and the dnd daemon's live actors but this session (`@gg:`, and first under `@`).
`actors.ts` asks the daemon for them with `list` on its socket (`$DND_SOCKET`, else
`~/.local/state/dnd/dnd.sock`); without a daemon there are none.
`@<actor>@@<query>` looks symbols up in that actor's folder.

The shared rules (tests first, code hygiene, commits) are in `../CLAUDE.md`.

pi loads `index.ts` through `jiti`, so there is no build step. After an edit, run
`/reload` in a running pi, or load only this extension into a fresh one with
`pi --no-extensions --extension .`.

## Tests

Run `node --test`. `index.test.ts` uses a Node module hook to stub `pi-tui`
and exercises bounded subprocess output and truncation through autocomplete.
`lsp.test.ts` covers the `@@` logic in `lsp.ts`, which imports nothing from pi,
and finds a real headless Neovim by its socket (skipped without `nvim`).
`scope.test.ts` covers where `scope.ts` takes symbols from, with a fake `exec`
and real files in a temporary directory. `actors.test.ts` and the actor tests in
`index.test.ts` run against `fake-dnd.ts` on a temporary socket; every other test
points `DND_SOCKET` at a missing one, so none asks the user's daemon. The `@@`
tests point `TMPDIR` at a temporary directory, so none asks the user's Neovims.

## Neovim side

- `@@` calls `nvim.lua` through `nvim --clean --headless --server <socket>
  --remote-expr`, which `dofile`s it on every call, in `$NVIM` and every other
  running Neovim. `nvimServers` finds each by the socket it starts on its own, its
  `v:servername` in `stdpath("run")`: `$TMPDIR/nvim.$USER/*/nvim.<pid>.0`, while
  that pid lives. A Neovim started with `--listen` elsewhere is only found as
  `$NVIM`. It reuses the LSP clients already running there and never starts one.
  A reply's `clients` count tells a Neovim without a client for the folder from
  one that found nothing.
- `--remote-expr` is synchronous, so the first call starts `workspace/symbol` and
  pi polls until it is done. Requests in flight live in `_G.pi_mention_symbols`.
- Lua runs in the user's editor. It must not steal focus, prompt or block.

## Where symbols come from

`scope.ts` picks the source for a folder, the cwd or a goblin's workspace:

1. LSP clients whose workspace overlaps the folder, in any Neovim.
2. For a goblin without one: the cwd's clients, keeping only symbols in files
   whose bytes match the goblin's copy, moved into its workspace. ctags covers the
   files `jj diff --from <cwd's @> --to @` lists in the goblin's workspace.
3. Otherwise ctags (universal-ctags) over `jj file list`.

A goblin's working copy is often stale after its Orc rewrites its commits, so a
failed `jj` call is retried with `--ignore-working-copy`. Never run
`jj workspace update-stale` there: it would rewrite the goblin's files.

## pi runtime

- Don't start timers, watchers, processes or sockets in the factory: some
  invocations load extensions without starting a session. Start them in
  `session_start` or in the command or tool that needs them, and stop them in an
  idempotent `session_shutdown` handler.
- Extensions also load in `pi -p` subagents and in goblins. Anything that
  assumes the user is watching a TUI must check `ctx.mode === "tui"` first.

## Style

TypeScript uses tabs and `biome-ignore` comments where a lint must be silenced;
`nvim.lua` uses two spaces.
`index.ts` opens with a doc comment saying what the extension does; keep it true.
