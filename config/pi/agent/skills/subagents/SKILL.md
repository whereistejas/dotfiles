---
name: subagents
description: >-
  Hand off work to faster models as subagents — goblins the `dnd` tool spawns with `fresh: true`, that start with nothing but their brief, run as pi TUIs in Rex tabs the user can join, and report back on their own. Run them in parallel when subtasks are independent. Use once a plan exists and the remaining work is implementation (writing code to a spec), read-only research (scouting a large codebase or docs), or mechanical jj/VCS actions (`jj commit`, describe, split, bookmarks). Don't use for planning, design, debugging an unknown cause, or a task that needs this conversation's unwritten context — spawn a forked goblin (no `fresh`) for that.
---

# Subagents

You plan and review; faster models do the work. A subagent is a goblin spawned with
`fresh: true`: it has no conversation but its brief.

Like every goblin, it runs as a pi TUI in a Rex tab beside yours. The user can switch
to it and type into it, and its final answer arrives here as a `<goblin-report>` at
the end of every run. Never run headless `pi -p` subagents: nobody can see or join
them.

```
dnd({ action: "spawn", fresh: true, name: "<name>", model: "anthropic/claude-sonnet-5-5", task: "<brief>" })
```

`spawn` returns at once. Keep working or return control; never sleep or poll waiting
for the report.

Prefer a subagent over a forked goblin whenever the task fits in a written brief, and
always once the conversation is long: a fork re-reads the whole conversation on every
step, which makes each turn slow and can exceed a small model's context (see
`AGENTS.md` → Workflow).

## Routing

| Task type | Examples | `model` / `tools` |
|---|---|---|
| `code` | implement a planned change, write tests, port a module | `anthropic/claude-sonnet-5-5` |
| `research` | read-only scouting of a large codebase or docs | `anthropic/claude-sonnet-5-5:medium`, `tools: ["read", "ffgrep", "fffind"]` |
| `ops` | `jj commit`/`describe`/`split`/`bookmark`, renames, formatting, boilerplate | `anthropic/claude-haiku-4-5` |
| `reasoning` | planning, design, root-causing, review | don't hand off — do it yourself |

- Context windows: haiku-4-5 has 200K tokens, sonnet-5-5 has 1M. A subagent that
  must read a lot shouldn't get haiku.
- Append `:<thinking>` (`low`, `medium`, `high`) to a model to set its thinking level.
- `tools` lists the only tools it may call, so read-only is enforced, not just
  requested. Name every tool it needs.

## Parallel

Spawn up to 5 for independent subtasks, one `spawn` call each. Keep one writer per
working copy:

- Every subagent that edits files gets `write: true`, its own jj workspace (a sibling
  `<repo>-<name>`; in a Rust project it starts warm with a background build, which
  the brief must mention: see `AGENTS.md` → Agent workspaces).
- Read-only subagents share the current working copy and need no workspace.

## Permissions

A subagent never asks for permission, so pi holds it to a policy:

- It may write only inside jj working copies and temporary folders.
- It may commit, push and write MRs. `force_push: true` lets it rewrite or delete
  remote branches. Nothing blocks a plain push: a subagent that mustn't push gets
  that in its brief, or no `bash` in `tools`.
- `subagents: true` lets it spawn and adopt goblins of its own; it receives their
  reports.

## Brief

A subagent can't see this conversation, and the tool adds nothing to its task. The
brief (`task`) must state:

- That nobody watches its tab: it mustn't ask for confirmation or stop on a question,
  but put what blocks it in its report.
- The exact files (or revisions, for `ops`) it may touch, as repo-relative paths, and
  for a writer that its cwd is its workspace, which it mustn't remove.
- Concrete instructions — the plan, not a goal.
- How to check it's done (tests to run, expected `jj log` output).
- What to push (bookmark, MR target), or that it mustn't push.
- What not to do: edits outside its files.
- The output it must end with:
  - `code`/`ops`: a handoff — result, files and jj change ids touched, test state,
    open questions.
  - `research`: a Markdown report of at most N lines, organised by the questions
    asked, with `file:line` references and a yes/no/maybe verdict per finding.

## Monitoring

- `dnd({ action: "peek", target })`: its latest turns so far.
- `dnd({ action: "send", target, message })`: a correction or answer; it lands
  after the current tool call (`when_busy: "queue"` waits for its run to end).
- `dnd({ action: "list" })`: every actor, with its status, Orc and folder.

## After

Read each report, then review the result yourself (`jj diff`, `jj log`) before
reporting back. The `jj-subagent-workspaces` skill covers integrating a writer's
commits; skip its cleanup step.

Once the work is integrated (or dropped), `dnd({ action: "close", target })`. It
stops the subagent and any goblins of its own, closes its tab and, for a writer,
stops the warm-up build, forgets the workspace (snapshotting any uncommitted edits
into its commit, which stays in the repo) and deletes the folder.
