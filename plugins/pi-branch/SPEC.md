# branch — spec

Fork the current pi conversation, or start a fresh one, in a second pi session
that runs in a Neovim terminal buffer, and post its result back into a
conversation when it settles. Fresh branches are what the `subagents` skill
starts, so every delegated session is a TUI the user can join.

## Goals

1. **Never block the conversation.** Delegated work, and work already in flight,
   runs in another session while the user keeps talking.
2. **Full context, no re-briefing, unless asked.** A branch is a fork of the
   session, so it already knows everything the parent knew. A fresh branch
   starts empty and gets a complete brief instead, which keeps every turn small.
3. **Results come back on their own.** When a branch settles, its final answer is
   posted into its receiver session, waking the agent there if it's idle.
4. **Attach and detach, like nvim.** Every branch is a pi TUI in an nvim terminal
   buffer. Foreground means showing that buffer; background means hiding it.
5. **jj-first and safe unattended.** A branch never asks for permission. It can do
   anything `jj` can undo. It never writes to a remote service, except pushing
   its own branches and MRs when allowed (by default only for fresh branches).

## Non-goals (v1)

- Running outside Neovim (`$NVIM` unset → the extension refuses with a message)
- Headless/RPC children, agent definitions, chains, parallel orchestration
- Surviving an nvim restart (buffers die with the nvim session)
- Stuck/idle detection, watchdogs, completion batching, pruned forks
- Automatic jj integration (rebasing/squashing a branch's commits)

## Terms

- **Worker**: the session doing the work, which reports when it settles.
- **Receiver**: the session that gets the report.
- **Branch**: one worker/receiver pair, with a short `name` (e.g. `scout-auth`).
- **Orc** and **goblin**: what the tool and its messages call a receiver and its
  workers. One Orc commands many goblins, and a goblin stays the same session for
  its whole life: when its process dies, the Orc resumes it instead of starting a
  replacement, and when its Orc goes, a new Orc adopts it.
- **Goblin names**: a goblin that owns a merge request is named
  `goblin-<mr>-<mr-desc>`, e.g. `goblin-75-loan-variants`; for a stack of MRs,
  `<mr>` is the lowest one. `resume` and `adopt` require a name and give it to the
  pi session as its display name too. The tool description states the convention.

## Two flows, one mechanism

### A. `branch` tool — the agent delegates up front

1. The agent calls `branch({ action: "start", name, task, model?, write?, fresh?, tools? })`.
2. The extension forks the current session at the current leaf into a new file.
   With `fresh: true` it forks nothing: it picks a new file path next to the
   forks, which pi creates at the worker's first message.
3. It opens a hidden nvim terminal running `pi --session <file> <brief>`, where
   the brief is the worker preamble plus `task`. `tools` becomes `--tools`, an
   allowlist (e.g. read-only research).
4. The tool returns immediately: "started branch `<name>` in buffer N".
5. The current session is the **receiver**; the new pi is the **worker**.

### B. `/bg` — the user backgrounds the turn that's running

1. The user types `/bg [name]` mid-turn. Extension commands run immediately, even
   while a turn is in progress.
2. The extension forks the session **at the last user message** into a new file,
   adding a marker entry: "This request is running in background branch
   `<name>`; its result will be posted here."
3. It opens a terminal running `pi --session <fork>` **in the current window**. The
   original pi's buffer is now hidden but keeps running.
4. The **original session becomes the worker**. It gets the worker preamble as a
   steer and the background permission policy. Its turn runs to completion;
   nothing is aborted or re-run.
5. The new fork is the **receiver**, and the user carries on talking there.

## Worker behaviour

- **Preamble**, sent as the first user text (flow A) or a steer (flow B). It's
  borrowed from pi-subagents:
  - "You are a background branch of the conversation above. Treat the inherited
    conversation as reference only; your job is only the task below." A fresh
    worker is "a background subagent" instead, with no inherited-conversation
    rule.
  - "Nobody is watching this terminal: don't ask for confirmation, don't end with
    a question you need answered to continue — report it instead."
  - "Finish with a handoff: result, files/changes touched (jj change ids), test
    state, open questions."
- **No nesting, unless allowed.** The worker sees no `branch` tool, and `/bg` is
  disabled inside a worker (env `PI_BRANCH_WORKER=1`). A worker started with
  `subagents: true` keeps the `branch` tool, so it can start fresh branches of
  its own; it's their receiver.
- **Permission policy.** It's enforced by a `tool_call` hook, not only by the
  prompt, and blocked calls return a reason the worker can report:
  - **Reads**: allowed anywhere (files, `jj log/diff/show`, read-only CLI verbs).
  - **Local writes**: allowed only inside a jj working copy, the branch's own or any other, where
    `jj` can undo them (`jj op log`/`jj undo`), and in the temporary folders. Writes elsewhere, and
    any write into a `.jj` store, are blocked.
  - **Remote writes**: blocked unless the branch was started with `remote: true`
    (the default for a fresh branch; `remote: false` overrides it), which allows `git push`/`jj git push` (force included) and GitLab/GitHub CLI
    writes, and nothing else remote. `subagents: true` drops the "no subagents"
    rule from the brief and keeps the `branch` tool. It's off by default. Otherwise blocked: this covers `ssh`/`scp`/`rsync host:`,
    `git push`/`jj git push`, write verbs of `aws`, `jira-cli`, the GitLab CLI and
    `curl`/`wget` with a method or body, and any MCP tool not marked
    `readOnlyHint`. It's a best-effort command denylist with a read-verb allowlist
    for known CLIs. Anything unclassifiable that looks remote is blocked.
- **Writers get a jj workspace** (flow A with `write: true`). The fork's cwd is
  set to a new colocated workspace `<repo>-<name>` (its own Git worktree), and
  the session header's `cwd` is rewritten to match. Read-only branches stay in the
  parent cwd. Flow B keeps its cwd because the process is already running.
  - The workspace comes from `agent-workspace add` (the dotfiles' `scripts/`, on
    `PATH`), the same script the `subagents` skill uses. In a Rust workspace it
    clones the parent's `target/` and starts a background warm-up build, so the
    worker doesn't wait minutes on a cold build. The script prints a brief line
    about that build (its log, what not to do), which the worker's brief carries.
  - The brief tells the worker the parent removes the workspace; it never removes
    it itself.
- **Model** (flow A): inherit the parent model unless `model` is given. Only pick
  `claude-haiku-4-5` for a fresh branch or when the fork fits comfortably within
  200K tokens. Flow B keeps its model.

## Reporting

- When a worker emits `agent_settled`, it writes its newest final assistant text
  to the receiver's inbox as one JSON file per report. An aborted run reports
  cancellation, labels any new assistant text as partial output, and enters
  `cancelled` status. It never reuses an answer from before that run.
- The receiver polls its inbox. For each report it calls
  `pi.sendMessage({ customType: "branch-report", content, display: true })` and
  deletes the file only after delivery.
  - **Idle wake**: if the receiver is idle, `sendMessage(triggerTurn: true)`.
    `before_agent_start` hooks run for it too (`messageType: "custom"`), and
    no user message is added to the receiver's history.
  - Pi marks the receiver busy during startup; further reports are steered into
    that run without a timer-based pending-wake guard.
- `content` is a preview of at most about 4 KiB plus the worker session path, so
  the full answer stays readable on demand.
- `content` is wrapped in `<goblin-report name="…" state="…">`, a notice in
  `<goblin-notice name="…">`, so the receiver never takes a goblin's words for the
  user's. A tool guideline says those tags, and `<session-message>`, are never the
  user speaking and never written by the agent. Borrowed from opencode's
  `<background-result>`.
- A report ends with the receiver's other goblins that are still running or
  starting ("Goblins still running:" and one `- name` per line), or "No other
  goblins are running.", so the receiver knows what's pending without a `list`.
- A worker that's steered or followed up and settles again reports again. Each
  report covers only what's new since the last one.
- A report addressed to a receiver that isn't running waits in its inbox and is
  delivered on that session's next `session_start`.

## Talking to a running branch

- `branch({ action: "peek", name })`: compact view of the worker's progress so
  far (tool calls, latest text), read from its session file.
- `branch({ action: "steer", name, message })`: writes to the worker's inbox; the
  worker calls `sendUserMessage(wrapped, { deliverAs: "steer" })`, or a plain
  follow-up turn if it's idle. The wrapper says: "Mid-run steering from the
  parent: … Incorporate at the next safe point; don't restart unless asked."
- `branch({ action: "list" })` and `/branches`: name, role, status (starting/running/
  idle/cancelled/exited), buffer, model, cwd.
- Each goblin's terminal buffer carries `b:pi_branch` (its name) and `b:pi_orc`
  (its Orc's session file), set when `start` or `resume` opens it. `adopt`,
  `list`, `peek`, `close` and `/fg` re-find the buffer when the recorded one no
  longer carries the goblin's name: the terminal whose job is the goblin's pi or
  one of its ancestors, else one whose name or `b:pi_session` has its session
  file. They tag it, record its number, or record none when this nvim has no such
  terminal.
- `/fg <name>`: show that branch's buffer in the current window. The user can
  type into it directly (native pi steering). `:b#` goes back.

## Resuming a session

`branch({ action: "resume", session, name, cwd?, model?, remote?, subagents? })`
reopens a saved session as a goblin of the calling session. The common case is a
goblin whose process died, started by an Orc that's gone too.

- `session` is a file path or a full session id. pi's own `--session <id>`
  doesn't search branch sessions, which live in their parent's `forks/` (often as
  `fresh-*.jsonl`), so the extension matches the id against the header of every
  session file under `~/.pi/agent/sessions`, and passes pi the file.
- The session runs in the cwd its header records: `pi --session <file>` always
  does. A `cwd` argument is only checked against it. A missing folder fails
  before anything opens, since pi would stop on a prompt in the hidden terminal.
- Refused while the session is live (registered in the mailbox with a running
  pid): two pi processes on one session file would interleave their entries.
  The error points to `adopt`.
- The file is opened as is, with `pi --session <file> --name <name>` in a hidden
  terminal like `start`'s: same id, same history, nothing copied or forked, and
  no brief. The caller gives it work with `steer`.
- It becomes a branch with a new id whose receiver is the caller. Earlier branch
  records of the same session file are deleted, so its worker attaches to the new
  one and an old receiver still running stops polling it; reports they hadn't
  delivered move to the new branch and reach the caller.
- It keeps the earlier record's `remote` and `subagents` unless the call sets
  them. A session that never was a branch defaults to `remote: true`,
  `subagents: false`. Without `model`, pi resumes the session's own model.
- The name is made unique among the caller's branches; that's the session name
  pi gets too.
- Its status starts as `idle`, so `close` works before it's been given work.
- `close` wipes its terminal like any branch's but never removes its folder:
  resuming didn't create it, even when an earlier record had.

## Adopting a live session

`branch({ action: "adopt", session, name, remote?, subagents? })` makes a running
session a goblin of the caller without restarting it. The common case is a goblin
whose Orc died or was replaced, still working or waiting in its terminal.

- `session` is a live session's name or id (as `list` shows them), or its file.
  Refused for the caller itself, for a session that isn't running (resume that),
  and for the caller's own Orc.
- The session file comes from the session's presence: pi writes the file only
  once there's an answer, so it may not exist yet.
- The session's terminal in the caller's nvim is found and tagged as for `list`
  below; the buffer its old record names may belong to another nvim.
- If the session already is a branch, its newest record stays: same id, workspace
  and inboxes, with `receiverFile` set to the caller, the new `name`,
  `adopted: true` and `remote`/`subagents` changed only when given. Its worker keeps
  reporting to the same inbox, so this works even when the session runs an older
  version of this extension. Older records of the session are deleted, their
  undelivered reports moving to the kept one.
- A session that never was a branch gets a new record with no workspace,
  `remote: true`, `subagents: false` unless given, and status `idle`.
- A receiver re-reads each branch's record on every poll and drops the ones whose
  receiver is now another session, so a still-running old Orc stops taking their
  reports.
- The worker side is told through two files: `branches/<branch-id>/name.json`
  holds the name to take, and `branches/sessions/<session-id>/adopt.json` names
  the branch. The session's poll loop picks up `adopt.json` within a second,
  attaches as that branch's worker (replacing the worker it had) and takes the
  name with `pi.setSessionName`. A session on an older version does neither until
  `/reload`, which attaches it at `session_start` and takes the name then.
- Adopting one of the caller's own goblins only renames it.
- `close` works as for any goblin; see below for its workspace.

## Messaging other sessions

Any two running pi sessions can message each other, but only when the user asks
for it. The tool guidelines forbid sending on the agent's own initiative.

- Each session with a session file registers itself in `presence.json` with its
  id, name, cwd and pid. The name is the pi session name (`/name`), or
  `<cwd basename>-<last 8 characters of the id>`. A session counts as live while
  its pid exists.
- `branch({ action: "list" })` also lists the other live sessions.
- `branch({ action: "send", name, message })` resolves `name` among the other live
  sessions by name, full id or short id, and refuses ambiguous or unknown targets.
  It writes the message to the target's inbox.
- Every session polls its inbox with the branch poll. A message is posted as a
  `session-message` custom message that names the sender, wrapped in
  `<session-message from="<sender name>" kind="request|ack|reply">`. It starts a turn if
  the session is idle and lands as a steer if it's busy. The receiving agent is
  told to act on the message and not to reply with `send`: the extension answers
  for it.
- On delivery the recipient sends the sender an ack quoting the message. The ack
  shows in the sender without starting a turn (`triggerTurn: false`), so it lands
  after the current turn if one is running.
- If the recipient is a branch worker, it also posts its receiver a notice that
  the sender messaged it and it acknowledged. A notice goes through the branch's
  `to-receiver` box but isn't a report: it doesn't start a turn either.
- When the recipient's run settles with a final answer newer than the one it had
  when the message arrived, that answer goes back to the sender as a reply, with
  the recipient's session file for the full text. A reply wakes the sender like a
  branch report. A cancelled run replies that it was cancelled. A branch worker
  still reports to its receiver as usual.
- Acks and replies never get an ack or reply, so two agents don't keep answering
  each other. Senders owed a reply are kept in memory: a `/reload` before the
  run settles drops the reply.
- Delivered message ids are recorded in the message's details, so `/reload`
  can't deliver a message twice. A file is deleted only after `sendMessage`
  accepts it.
- On `session_shutdown` the session unregisters. Its directory is removed unless
  messages are still waiting; those are delivered when the session runs again.

## Closing a branch

`branch({ action: "close", name })`, called by the receiver agent once the report
is handled and the branch's commits are integrated (or dropped):

- Refused while the worker is running.
- Delivers any report still in the inbox, then stops tracking the branch.
- Wipes the worker's terminal buffer, which ends its pi. After an nvim restart
  restores the worker into a new buffer, that buffer is found by its
  `b:pi_session.file`; the recorded buffer number is only trusted while it still
  carries the branch's `b:pi_branch`, and is re-found first as for `list`.
- For a write branch, `agent-workspace remove`: stops the warm-up build, forgets
  the jj workspace (snapshotting any uncommitted edits into its commit, which
  stays in the repo) and deletes the folder. Skipped, and said so, while another
  branch record or another live session (the caller included) has its cwd inside
  the workspace. Only a branch's own record carries a workspace: a resumed or
  never-a-branch adopted goblin has none, so its folder always stays.
- Deletes `~/.pi/agent/branches/<branch-id>/`. A terminal that exits after that
  writes no exit file.

## Lessons borrowed from pi-subagents

Each of these was a bug upstream (CHANGELOG refs in `/tmp/scout-pi-subagents.log`).

Forking:
- Fork from a throwaway `SessionManager.open(parentFile)`, never the live one,
  or the parent's own tool result leaks into the fork. If the returned fork file
  doesn't exist yet, write it ourselves.
- Strip signed/redacted Anthropic thinking blocks (including inside
  `context_edit` replacements). Signatures don't survive a fork; the worker keeps
  its thinking level.
- Strip the parent's own `branch` tool calls/results and `branch-report`
  messages from the fork, so the worker doesn't try to continue orchestration.
- Store forks under `<parent-session>/forks/` so `pi -c` isn't hijacked.
- Rewrite the fork's session-header `cwd` to the worker's cwd (realpath), or the
  worker resumes in the parent's directory.
- Fail closed: no persisted session or leaf, or a bad cwd → `start` fails before
  anything is forked or opened. Never silently downgrade.
- Workers are started by nvim, so they get nvim's environment, not the parent pi's.

Worker:
- Preamble as a user-text prefix: "treat the inherited conversation as reference
  only; don't answer prior messages". Forked children otherwise carry on the
  parent's conversation.
- The same brief says: "You are not the parent: don't start branches. Use your
  tools; never print tool calls or patches as text." It's in the brief rather
  than the system prompt so flow B can deliver it as a steer.

Steering:
- Wrap every steer: "Mid-run steering from the parent: … Incorporate at the next
  safe point; don't restart unless asked."
- Report a steer as `queued` when written and `delivered` only once the worker
  sees the matching user `message_end`. `peek`/`list` show which.
- A steer arriving between `agent_end` and `agent_settled` is held until settled
  and then sent as a follow-up, not fired as an early idle prompt.
- A steer doesn't interrupt an in-flight tool (e.g. a long `bash`); it lands after
  it. Say so in the tool description.

Reporting:
- Delete an inbox file only after `sendMessage` accepts it. Every report has an
  id, and delivered ids are remembered, so `/reload` can't double-send.
- Idle wake = `sendMessage(triggerTurn: true)`, never a synthetic user message,
  which would pollute the receiver's history. Pi's startup busy state prevents
  duplicate starts; no pending-wake timeout is needed.
- Poll inboxes (about 1 s); don't use `fs.watch`, which hung reloads on macOS.
- Preview at most about 4 KiB, cut on a UTF-8 boundary, plus the session path.
- If the worker's terminal exits before it reports, report that as a failure
  with the last lines of the buffer.

Parent guidance (the `branch` tool description):
- Branch only when the user asks, directly or through instructions (e.g.
  AGENTS.md says "delegate searches"). Size alone isn't a reason.
- After `start`, return control or keep working. Never sleep or poll waiting for a
  report; it wakes you.
- One writer per working copy: writers get a jj workspace.

Deliberately not borrowed: detached SDK runners, agent definitions, chains and
workflows, watchdog models, acceptance ledgers, stuck/idle heuristics,
completion batching, pruned forks, deadline checkpoints, tool-call id
rewriting (same provider family), prompt-cache-key rewriting (Anthropic
caching is prefix-based, so forks already share it).

## State on disk

`~/.pi/agent/branches/<branch-id>/`: `meta.json` (name, worker and receiver
session files, nvim buffer, cwd, workspace, status), `to-receiver/`,
`to-worker/`. Session files stay where pi puts them.

`~/.pi/agent/branches/sessions/<session-id>/`: `presence.json` while the session
runs, `inbox/` for messages from other sessions, and `adopt.json` while an
adoption waits for the session to notice it.

## Scenarios

1. **Search, steered (the original ask).** "Find every place we read the
   default database name." The agent calls `branch start` with name `scout-srcdb` and
   returns at once. Two minutes later: "what's it found so far?" → `peek`. "Skip
   tests, also check wst-master" → `steer`. The report lands; the agent uses it in
   its next answer.
2. **Unblock a long turn (this conversation).** The agent is waiting on a 5-minute
   scout. The user types `/bg scout`. A new pi opens in the same window on the
   fork, ending at the user's request plus a marker. The user keeps designing in
   the new session. The original finishes the scout in its hidden buffer, and its
   report appears in the new session.
3. **Foreground to steer by hand.** `/fg scout` shows the worker; the user types a
   correction straight into its TUI, then `:b#` back. When the worker settles, the
   receiver gets a report.
4. **Blocked remote write.** A worker decides to `jj git push`. The hook blocks it.
   Its handoff says "push needed". The receiver agent asks the user, then the user
   pushes or tells the agent to.
5. **Worker needs a decision.** The report ends with an open question. The
   receiver agent asks the user, and the answer is sent with `steer` (follow-up
   if the worker is idle). The worker continues and reports again.
6. **Writer branch.** "Port module X in the background." `branch start` with
   `write: true` creates the workspace `../dotfiles-port-x` and the worker edits
   there. The report lists change ids; integrating them is a normal jj step done
   by the receiver agent (`jj-subagent-workspaces` skill), which then calls
   `branch close` to wipe the buffer and remove the workspace.
7. **Receiver gone.** The user closes the receiver pi before the worker finishes.
   The report waits in the inbox and is delivered when that session is resumed.
8. **Out of scope check.** pi isn't inside nvim → `/bg` and `branch start` fail
   with "branch needs Neovim ($NVIM)". Nothing is forked.

## Open questions

- Flow B: the foreground fork and the background original share one working copy.
  Is a marker telling the receiver agent to leave the worker's files alone enough?
- Should `/fg` also work for a worker whose turn has finished (to continue it
  interactively), or only for running ones? Spec assumes both.
- Remote-write denylist: which CLIs besides `aws`, `jira-cli`, the GitLab CLI,
  `ssh`, `git`/`jj` push, `curl`, `wget` matter (e.g. `kubectl`, `gh`, `pfs`)?
