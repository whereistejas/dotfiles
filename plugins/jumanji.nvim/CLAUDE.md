# jumanji.nvim

A jj UI for Neovim: log views (`jumanji://log/…`), file contents and diffs at a
revision (`jumanji://<root>//<rev>/<path>`), annotate, a picker, the `:J` command
and a statusline component. The shared rules (tests first, code hygiene, commits)
are in `../CLAUDE.md`.

## Tests

`nvim --clean -l tests/run.lua [filter]`. Each test builds jj repos in a temporary
dir and drives a real nvim over RPC (`tests/helpers.lua`). That nvim has had a UI
attach and detach, as in a background servery session, so a message that needs a
hit-enter prompt blocks it and fails the test instead of passing unnoticed.

## Conventions

- jj runs from `jj.lua` only. The exception is `:J` in `cmd.lua`, which runs the
  user's own jj command line in a terminal.
- jumanji never snapshots the working copy on its own: every jj read passes
  `--ignore-working-copy`. Only commands the user triggers that jj itself
  snapshots for (log actions, annotate, `:J`) may snapshot.
- `status.get` runs on every statusline redraw. It only reads the cache; jj is read
  in the background, and again after every jj operation in the repo (`watch.lua`).
  Keep that split.
- jj runs in the background (an `on_done` callback) for logs, previews and log
  actions, so nvim never waits on it. Only the picker, `:J` completion and
  annotate still wait. `tests/perf_spec.lua` holds this with a fake jj that
  takes a second.
- Tabs, LuaLS annotations on public functions.
