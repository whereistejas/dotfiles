# pi-dnd — spec

A pi session takes part in dnd through this extension. The daemon (`../dnd/`) keeps the
tree of actors and routes the messages between them; the extension is its hands inside pi.
It tells the daemon who this pi is, turns what the daemon delivers into messages in the
conversation, reports back when a run ends, holds a goblin to the caps it was granted, and
gives the agent a `dnd` tool to command other actors.

## The connection

On `session_start` the extension sets `DND_ACTOR` to the session id in pi's own
environment, which bash children inherit, so the daemon can tell whose processes they are.
Then it connects to `~/.local/state/dnd/dnd.sock` (or `$DND_SOCKET`) and says hello:

```json
{"pi":{"actor":"<session id>","name":"<name>","session":"<session file>","cwd":"<cwd>","pane":"rex:<$REX_BLOCK>","pid":<pi's pid>}}
```

The pane is `rex:$REX_BLOCK`. A pi outside Rex, or without a saved session, has nowhere
the daemon could reach it, and stays off the socket. The name is the session name with
whitespace turned into dashes, or `<cwd basename>-<last 8 characters of the id>`. The pid
lets the daemon find what runs under pi, which `list` counts and `close` ends.

While the daemon is down the extension retries with backoff (250 ms, doubling up to 5 s)
and says hello again on every connect, under the session's current name. Lines pi sends
meanwhile wait and go out after the hello; a `dnd` tool call fails at once. Nothing ever
waits on the daemon.

## Lines

Everything after the hello is JSON lines, one object with one key each (serde's external
tagging). The daemon pushes:

| Line          | Effect                                                                     |
|---------------|----------------------------------------------------------------------------|
| `supervision` | Replaces the policy: `free`, or `supervised` under its effective caps.     |
| `renamed`     | Sets the session name; the next hello uses it.                             |
| `deliver`     | A message for this pi; see below.                                          |
| `response`    | The answer to the oldest command not yet answered.                         |

pi sends `started` and `settled` about runs, `accepted` and `consumed` about deliveries,
and `command` from the `dnd` tool.

## Runs

pi says `started` on every `agent_start` and `settled` on every `agent_settled`, whatever
started the run: a delivery, a prompt the user typed, or pi itself. `agent_end` doesn't end
a run, since pi may go on with a retry or a queued message. The daemon shows the actor
running from `started` until `settled`, and takes nothing else as a sign of either. A
restarted daemon has forgotten that pi runs, so the extension says `started` again on
every connect while pi isn't idle.

## Deliveries

| Body      | Shown as                                                        | Starts a turn |
|-----------|-----------------------------------------------------------------|---------------|
| `input`   | the text as written: from the user or this actor's parent      | yes           |
| `request` | `<session-message from="<id>" kind="request">`                  | yes           |
| `reply`   | `<session-message from="<id>" kind="reply">`, with the transcript | yes         |
| `report`  | `<goblin-report from="<id>" state="answered\|cancelled">`       | yes           |
| `down`    | `<goblin-notice actor="<id>">` with the exit code and last output | yes         |
| `notice`  | `<goblin-notice>` (freed, adopted)                              | no            |

Each delivery goes in with `sendMessage` as a displayed custom message: a notice as
`dnd-notice`, everything else as `dnd-message`. The model reads its text, tags included,
as a user message. Input and requests are steered or queued as a follow-up by their
`when_busy`, and replies, reports and downs are steered; each of them starts a run when pi
is idle (`triggerTurn`). A notice waits for the next turn.

The transcript draws a delivery the way it draws a tool call. A header names its kind (the
body's), who it's from and how it ended: the sender's name as the envelope's `names` gives
it (its id when it doesn't; `user` or `daemon` when not an actor), or for a down the actor
that died; then `answered` or `cancelled` for a report or reply, `exit <code>` or `killed`
for a down. The daemon names every actor an envelope mentions as it sends it. Below the header come the first 5 lines of its text without the tag around it, as
they wrap, and pi's expand key (`app.tools.expand`) shows the whole text as Markdown. The
message's details keep the id, kind, name and state.

pi acknowledges each delivery, and only once pi has it:

1. `accepted(id)` once pi takes the message, which is when it reaches the conversation.
   `sendMessage` reports no failure to an extension: an idle pi starts a run with the
   message, which can fail, and a busy one queues it, and its abort and dequeue keys drop
   the queue without telling extensions. A notice is taken as soon as it's sent.
2. `consumed(id)` when the message reaches the conversation (the `message_start` of a
   `dnd-message` whose details carry the id), which is when the model sees it. A notice
   starts no turn and is never consumed.
3. `settled(outcome)` on every `agent_settled`, whatever started the run. The daemon
   reports it to the parent and answers with it the requests the run consumed.

A message handed to an idle pi while it compacts would start a run beside the compaction,
so deliveries wait from `session_before_compact` until `session_compact` or
`session_compact_failed`, and then go to pi in order. A message
pi never took stays unacked: the daemon delivers it again on the next hello, and the
extension hands it to pi again. One pi already took is only accepted again.

The outcome is `answered` with the run's newest answer and the session file as its
transcript, or `cancelled` with whatever the run answered before an abort. An answer from
before the run is never reported.

## Policy

A free actor runs under no policy. A supervised one works under the base policy: it may
commit, push and write MRs, and write only inside jj working copies and temporary folders.
The `tool_call` hook blocks anything else, naming the reason. Its effective caps then add
or narrow:

- `tools`: `only` lists the only tools it may call.
- `subagents`: needed for the `dnd` tool's `spawn` and `adopt`. The daemon refuses them
  too; the hook only saves the round trip. The other `dnd` actions are always allowed.
- `force_push`: needed to rewrite or delete a remote branch. A `git push` is forced with
  `-f`, `--force*`, `--mirror`, `--delete`, `-d`, `--prune`, or a refspec starting with
  `+` or `:`. `jj git push` has no force flag and always overwrites like
  `--force-with-lease`, so the hook runs it with `--dry-run` in the folder the command's
  `cd`s lead to, and blocks it when it would move a bookmark sideways or backwards or
  delete one. It also blocks when the dry run fails or times out (30 s), prints a line it
  can't classify, or the folder can't be told.

The hook reads commands as typed: a push behind an alias or a script goes unseen.

Until the daemon says otherwise a pi is free, and it keeps the last supervision it heard
while the daemon is away.

Every supervision the daemon tells also goes out on pi's event bus (`pi.events`) as
`dnd:supervision`, with the line's value, for other extensions: `pi-window-title` leads the
terminal title with ⚫ while the actor is free and 🔴 while it's supervised. A pi off the
socket hears none, so its title has no marker. dnd itself leaves Rex tabs unlabelled, so they
show that title.

## The `dnd` tool

One action per call, each an `ActorCommand` on the wire; the tool returns the daemon's
`response`, and a `refused` fails the call.

| Action   | Needs            | Sends                                                                  |
|----------|------------------|------------------------------------------------------------------------|
| `spawn`  | `name`, `task`   | a fork of this session (or `fresh`), in this folder (or a new workspace with `write`), under the caps given |
| `adopt`  | `target`         | under the caps given                                                   |
| `send`   | `target`, `message` | with `when_busy`, default `steer`                                   |
| `free`, `resume`, `peek`, `close` | `target` |                                                   |
| `list`   |                  | the filters given, all ANDed: `cwd`, `name`, `status`, `under`         |

The caps default to none (`tools: all`). A `tools` cap is checked against pi's own tool names
(`pi.getAllTools()`) before anything is forked or sent: a name pi doesn't have fails the call
with "unknown tool `Read`; did you mean `read`?", naming the case-insensitive match if there
is one and otherwise listing the known tools. The policy's own check stays exact, so a name
that slipped through would have the goblin refused every call. `/dnd` sets no caps and needs
no such check. `model` defaults to this session's model and
thinking level. A fork is written by the extension: the active path up to now, without the
`dnd` calls, notices, `/dnd` forests, or tool calls left without a result, and without
signed thinking. It keeps every other delivery, as it keeps the user's messages.
Each outgoing message gets a fresh UUID as its id.

`list` shows only the actors every filter given admits: `cwd`, those whose folder, or whose
workspace's source repo, is that folder or under it (a relative one is taken from this
session's folder); `name`, a glob over names where `*` matches any run of characters and `?`
any one; `status`, `live` (not dead), `running`, `idle` or `dead` (exited or closed); and
`under`, an actor and its goblins, all the way down, by name or id. Blank ones are dropped.

## The footer and `/dnd`

On dnd, the footer shows this actor's live goblins (its direct children that aren't dead) as
`🔴 <count>`, under the status key `dnd`, and nothing while it has none or the daemon is
away. The extension asks `list` again on every connect, after its own `spawn`, `close`,
`free` and `adopt`, when a goblin's report or down arrives, and every 10 s for changes made
elsewhere.

`/dnd [--cwd DIR] [--name GLOB] [--status S] [--under NAME]` shows the forest `list`
returns through those filters, as the tool takes them, in the transcript, as a `dnd-forest`
entry that pi renders but never sends to the model. Each live actor gets a line of aligned
columns: its name behind its place in the tree (`├─ ` and `└─ ` under its parent, `│  ` carrying deeper
levels) and ⚫ for a root or 🔴 for a goblin; its status, running in the theme's success
colour, starting in its warning colour, idle plain; its folder's basename; and what it's
doing, then `· N bg` when it has background processes. The tree and the branch holding this
actor come first, and a goblin whose parent isn't live is a root of its own. Every dead
actor, a closed one too, folds into one dimmed line at the bottom, `N dead: name, name, …`,
naming as many as fit. No line is wider than the width pi renders it at: what an actor is doing is cut first,
with `…`, then the columns.

What an actor is doing is the newest `window-title` summary in its session file, or else
its newest session name, read back from the end of the file only as far as needed. pi runs
an extension command at once, even mid-run.

A closed actor stays listed, dead, until it's forgotten, so `resume` can reopen it.
`/dnd forget <name>` drops a dead actor and its goblins, all dead too, from the daemon, so
they leave the forest; their session files and folders stay. It's a command for the user,
sent on a connection of its own as the CLI sends one, so the `dnd` tool can't forget.
Anything else after `/dnd` is refused, naming the two forms. A failure shows its own
message, which names dnd once: `dnd refused: …` for a refusal.
