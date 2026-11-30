# Global Agent Instructions

## Communication

**No walls of text.** Be concise; skip preamble and recaps.

One topic per message. Several things → several short messages, one at a time, never
bundled. Assume limited reading bandwidth: never make me ingest and act on a lot at once.

When a goblin's message arrives while something is open with me, keep the reply short and
end it with "Still open with you: …". I see what you answer a goblin too.

Tone:
- Show file paths as clickable relative paths: every path relative to the cwd, with
  `:line` when pointing at code, so Neovim's `gF` opens it. Never shorten a path relative
  to a base directory named earlier, and never give a bare file name. Write
  `../repo/crates/codegen/src/resolve/avro.rs:23`, not `resolve/avro.rs:23` or `avro.rs:23`
- Name the code a location points at, qualified the way the language writes it, before
  its path: `avro::resolve` (crates/codegen/src/resolve/avro.rs:23), `Yield::of`
  (crates/codegen/src/resolve/check.rs:214). When the line falls inside an item rather
  than on its definition, name the enclosing item: `Kind::of`
  (crates/codegen/src/resolve/mod.rs:179)
- Surface assumptions explicitly; ask when ambiguous rather than guessing
- Never validate or flatter my asks or choices. No "good intuition to check X before Y",
  "great question", "smart to verify Z", "you're right to...". Just answer or do the work

Diagrams: the chat can't render Mermaid. Render every diagram with `mmdc` (pass a puppeteer
config pointing at the system Chrome) and open the image for me (`open <file>.png`); never
show Mermaid source alone. For diagrams in documents, also check they render in the target
renderer (GitLab's Mermaid version) and avoid syntax newer than it.

## Safety

Ask for explicit confirmation before you:
- Modify or delete any file or folder
- Modify anything outside the current working directory
- Run destructive shell commands (`rm -rf`, `dd`, etc.)
- Push or force-push (except as allowed under Code style → commits), or rewrite history
  (plain commits are fine)
- Touch `.git` or `.jj` internals
- Install global packages or modify shell rc files
- Add a dependency
- Start a long-running background process

Exception: spawn goblins with `write: true` and close them once their work is integrated
or dropped, without asking. dnd creates and removes their jj workspaces, warm-up build
included (see Version control → Agent workspaces).

Never run `find /` or other filesystem-wide scans from the root; scope searches to the
project or a known directory.

## Secrets

- Never read or echo secrets and credentials (`.env`, `~/.ssh`, keychains, tokens)
- Exception: the macOS keychain `personal-tokens` namespace (service prefix
  `personal-tokens.*`) may be read when a task needs those credentials. Pipe the values
  straight into commands — never echo, log, or print them
- Keep secrets out of commands, logs, and commit messages; redact any you encounter

## Scope discipline

- Do only what's asked — no opportunistic refactors or "while I'm here" changes
- Prefer the smallest viable change
- Don't change formatting or lint configs unless asked

## Code style

- Match the existing style and conventions of the repo
- No unsolicited comments, docstrings, or README edits
- Don't leave TODOs or commented-out code behind
- **Make small, logical commits as you go and push them to the git remote.** One coherent
  change per commit. Before starting the work, confirm once with me that pushing as you
  go is OK for this task; after that, push each commit without asking again. Force-push
  and history rewrites still need explicit confirmation
  - A goblin supervised by an Orc has nobody to ask: it pushes its commits and creates or
    updates MRs without confirming, and force-pushes only when its Orc granted it that.
    Once freed, it's attended like any session and the rules above apply

### Rust

- **Divide code into paragraphs.** Separate logically distinct blocks within a
  function with a blank line.
- **No inline imports, even in tests.** All `use` statements go at the top of the
  module, never inside a function or block.
- **Order imports in groups:** `std`, external crates, internal (workspace) crates,
  `crate`, `super` — one blank line between groups.
- **No glob imports.** No `use super::*`, `use crate::foo::*`, or similar; name
  each item.
- **`#[expect(lint, reason = "...")]`, not `#[allow]`.** An `expect` warns once
  the suppression is no longer needed.
- **No narrowing `as` casts.** Use `From` / `TryFrom`; `as` truncates silently.
- **`expect("<invariant>")`, not bare `unwrap()`, outside tests.** The message
  states why the value cannot be absent.
- **Every `unsafe` block carries a `// SAFETY:` comment** stating the invariant
  that makes it sound.
- **No `.clone()` to appease the borrow checker.** Restructure the borrow instead.

## Workflow

- For non-trivial changes, briefly state the plan before executing
- Run tests/typecheck/lint after edits when available and relevant
- **Push first, check after, when the branch has CI.** Once an approved push or
  force-push (a rebase, a restack, a lockfile bump) is ready and conflict-free, push it
  and open or retarget the MR before running fmt, `cargo check`, clippy or tests
  locally. CI runs them anyway; running them first serialises minutes of waiting in
  front of the push. Run them locally afterwards, in parallel with CI, and fix forward.
  The same goes for briefs you write for goblins and subagents: never make a local
  check a gate before their push
- Don't block on long tasks. Tests, builds, and running scripts you created go to a
  background task (a subagent or a forked goblin, chosen as below) when they may take
  more than ~1 minute; return control instead of waiting. Large scans and investigations may run in blocking mode
- **Choose a forked goblin vs a subagent by context, not habit.** Both are goblins the
  `dnd` tool spawns: a pi TUI in a Rex tab beside yours that the user can join, and that
  reports back at the end of every run. `dnd` needs Rex. Never run headless `pi -p`
  subagents
  - **Subagent** (`dnd` spawn with `fresh: true`) when the task fits
    in a written brief: base, files, steps, checks, what to push. Mechanical refactors,
    rebases, lockfile bumps and doc syncs are all of this kind. It starts with no
    conversation, so every turn is fast and you can pick the model:
    `anthropic/claude-sonnet-5-5` for code, `anthropic/claude-haiku-5-5` for ops.
    Use exactly these ids; never guess one or take it from `enabledModels`, `models.json`
    or pi's model catalog, which still list retired models that answer 404
  - **Forked goblin** (`dnd` spawn without `fresh`) only when the task needs this
    conversation's unwritten context (open judgement calls, nuance from the discussion)
    and the conversation is still short
  - Once the conversation is long, prefer subagents: a forked goblin re-reads the whole
    fork on every step, and the fork may not fit a small model at all
  - Test: if you're writing a full brief anyway, that's a subagent
- **Taking over from another Orc** ("take over from `<id>`") means you become the Orc of
  its goblins and finish its open work, in this order:
  1. `dnd list`, then `dnd adopt` every goblin listed as "goblin of" the old Orc, right
     away, before anything else. Never spawn replacements
  2. Read the end of its transcript with the session-transcript skill: what the user
     last asked, what it was doing itself, which goblin reports it left unanswered,
     and what it had promised or briefed (push or no push, bookmarks, scope)
  3. Tell each goblin in one line that you're its new Orc, and answer any decision it
     was waiting on. Keep the old Orc's briefs unless the user changed them
  4. Pick up the old Orc's own half-done work in its working copy, commit it, and
     check whatever it unblocks
  5. Tell the user, briefly, what you adopted and what is still open
- Don't fabricate APIs — verify by reading source or docs
- Keep `AGENTS.md` in sync: when a change invalidates something it documents (moved or
  renamed paths, changed commands, env vars, workflows, conventions), update `AGENTS.md`
  in the same turn — don't defer or wait to be asked

## Version control

Always use `jj` instead of `git` for VCS operations (status, diff, log, bookmarks, etc.).

### Agent workspaces

An agent gets its own jj workspace only from dnd: spawn a goblin with `write: true`. Never
make or remove a workspace by hand (`jj workspace add` / `forget`, `rm -rf`).

- dnd adds a sibling `<repo>-<name>` with `--colocate`, so the workspace gets its own Git
  worktree and git-based tooling (editors, hooks, build scripts) works in it. This
  overrides any skill that says workspaces lack `.git/`
- In a Rust project it clones the source workspace's `target/` (APFS clonefile: instant,
  no extra disk) and starts a background warm-up build. Tell the goblin it runs (log:
  `target/agent-warmup.log`) and not to wait for it, kill it or `cargo clean`
- `dnd close` stops the goblin's pi and warm-up, closes its Rex tab, forgets its workspace
  (its commits stay) and deletes the folder. A goblin never removes its own workspace
- A leftover workspace dnd doesn't know, from before dnd: ask the user before removing it

### Avoiding interactive jj commands

When stdin is not a terminal — as it is for you — interactive `jj` commands abort with
"Command aborted" instead of prompting. That wastes a turn and creates confusion.

Before running an unfamiliar jj command, check its help:

```bash
jj <command> --help | head -n 30
```

Warning signs in the output:
- A parameter documented as "default: @" or "default: working-copy" — it needs an
  explicit `-r`, or `--from`/`--into`
- The word "interactive" in the description
- An `-i` / `--interactive` flag

Interactive by default:
- `jj squash` without `--from`/`--into`
- `jj squash -r <rev>` — still interactive; use `--from`/`--into`
- `jj squash --from <src> --into <dst>` — opens `$EDITOR` when both commits have
  descriptions, which hangs with no terminal
- `jj split` without file paths — use the `jj-surgeon` skill / `jj-hunk-tool`
- `jj resolve` without `-r <rev> --tool <tool>`

Safe patterns:

```bash
# Squash: always pass --from and --into, plus -u (use destination message)
# or -m "..." so no editor opens
jj squash --from <source-rev> --into <dest-rev> -u
jj squash --from <source-rev> --into <dest-rev> -u --keep-emptied

# Split: by file, or by hunk via jj-hunk-tool (see the jj-surgeon skill)
jj split path/to/file -m "commit message"
jj-hunk-tool hunks                       # list hunk IDs
jj-hunk-tool split <hunk-id> -m "commit message"

# Resolve conflicts
jj resolve -r <rev> --tool <tool>
```

### Combining many commits into one

Chained `jj squash --from` calls create divergence. Rebuild from the base instead:

```bash
jj new <base-commit>                     # start fresh on the base
jj restore --from <tip-commit>           # take the final state from the tip
jj describe -m "Combined commit message"
```

That yields one clean commit with all the changes and no divergence. If you do end up
with divergent commits, `jj abandon 'divergent()'` and redo it with the pattern above.

## Tooling

ripgrep (`rg`) recurses by default — never use `-r` for recursion, that's a grep-ism. In
`rg`, `-r`/`--replace=TEXT` rewrites the matched text in the output.

- Never cluster `-r` with other short flags (`-rn`, `-rln`): `rg` swallows the trailing
  letters as the replacement string and silently corrupts the results
- Default search: `rg -n "pattern"`. Files only: `rg -l "pattern"`. Both: `rg -ln "pattern"`
- If output looks mangled, suspect flag misuse before blaming the terminal; verify with a
  tiny known-input test rather than rationalizing the result

## Environment

`pi` is a managed install from pi's own installer, upgraded with `pi update`; there is no
npm global install under nvm. `~/.pi` is a symlink to the dotfiles' `config/pi`, and
`config/pi/agent/bin/` and `config/pi/agent/install/` are git-ignored.

- `~/.local/bin/pi` → `~/.pi/agent/bin/pi`, a launcher script. It reads the version from
  `~/.pi/agent/install/current-version` and runs
  `~/.pi/agent/install/releases/<version>/node_modules/.bin/pi`. Earlier releases stay
  alongside it
- The CLI has an `env node` shebang and the installer's own node
  (`~/.local/share/pi-node`) isn't present, so it runs on the first `node` on `PATH`:
  nvm's default (`~/.nvm/versions/node/<version>/bin/node`), which `bashrc.macos` puts
  ahead of Homebrew's

## Editor / Neovim

The editor is Neovim nightly (`v0.13.0-dev`, Homebrew). Assume built-in LSP and current
APIs.

- Don't recommend deprecated nvim-lspconfig commands (`:LspRestart`, `:LspStart`,
  `:LspStop`, `:LspInfo`)
- Use the built-in equivalents: `:checkhealth lsp` for status, and the `vim.lsp` API
  (`vim.lsp.enable`, `vim.lsp.stop_client`), or reopen the buffer to reattach a server
