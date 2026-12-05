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
| `tick`    | a `dnd-tick` entry, never sent to the model; see [Golems](#golems) | no          |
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

A tick is not a message: it goes in with `appendEntry` as a `dnd-tick` entry (its header, the golem's name and how the
run ended, over the first lines of what it answered, drawn like any delivery), and is accepted at once. A fork leaves it
out, like a `/dnd` forest.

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
- `subagents`: needed for the `dnd` tool's `spawn` and `adopt`, and for `close` on a goblin
  or golem outside its own subtree. The daemon refuses them too; the hook only saves the
  round trip for `spawn` and `adopt`. The other `dnd` actions are always allowed.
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
terminal title with ⚫ while the actor is free, 🔴 while it's supervised and 🟡 for a golem. A pi off the
socket hears none, so its title has no marker. dnd itself leaves Rex tabs unlabelled, so they
show that title.

## The `dnd` tool

One action per call, each an `ActorCommand` on the wire; the tool returns the daemon's
`response`, and a `refused` fails the call.

| Action   | Needs            | Sends                                                                  |
|----------|------------------|------------------------------------------------------------------------|
| `spawn`  | `name`, `task`   | a fork of this session (or `fresh`), in this folder (or a new workspace with `write`), under the caps given |
| `golem`  | `name`, `task`   | a fresh golem in this folder, with `every`, `timeout`, `until` and `model` (this session's when absent, and the call fails if it has none); see [Golems](#golems) |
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

## Golems

A golem is the third kind of actor, beside Orcs and goblins: a pi that runs one standing
prompt on a schedule, in one continuing conversation, and shows each answer to its maker's
user without telling its maker's model. Any actor may make one, Orc or goblin, with the
`dnd` tool's `golem` action; it needs no cap. A golem makes nothing itself.

### What the maker sets

| Field     | Default             | Meaning                                                         |
|-----------|---------------------|-----------------------------------------------------------------|
| `name`    | required            | as for a goblin                                                 |
| `task`    | required            | the standing prompt, delivered on every tick                    |
| `every`   | `5m`                | how often it ticks                                              |
| `timeout` | `30s`               | how long one tick may run before it's aborted                   |
| `until`   | `2h`                | how long after it's made the golem is closed                    |
| `model`   | the maker's model   | `provider/id[:thinking]`, locked for the golem's whole life     |

Durations are a positive whole number (below 2³²) and a unit, `s`, `m` or `h`; the extension checks them before it
sends, since the daemon drops a connection that sends one it can't read. Every one of them always has a value, the
daemon's default when the maker gives none: no golem runs without a timeout or a deadline. A golem starts fresh, never from a fork, and
borrows its maker's folder.

### Ticks

The daemon keeps each golem's schedule, in its store, with the actor, so it survives a restart. Its first tick
is the task delivered when it's made, so it goes out as soon as its pi connects, and then one falls due every
`every` after the last that fell due. A tick delivers the task as `input` from the maker. When the golem is still
running, or an input from its maker is still unconsumed, the daemon skips that tick instead of queueing it, and the
next falls due `every` from then. A daemon that was down when ticks fell due sends one at once, not the ones it
missed. The daemon thread wakes for the next tick or deadline, and sleeps (at most a minute) while no golem lives.

The golem's extension aborts a run that has lasted `timeout` (`ctx.abort()`), counted from the first
`agent_start` after the last settle, whatever started the run, so a prompt the user types in the golem's pane is
capped too.

### What the maker sees

Every settle of a golem goes to its maker as a `tick` delivery, with the run's outcome:
`answered`, or `cancelled` with what it answered before a timeout or an abort. The maker's
extension draws it as a `dnd-tick` entry (`appendEntry`), headed with the golem's name and how
the run ended, and never sends it to the model: it starts no turn and is accepted as soon as
it's appended, and never consumed. A maker that wants the result reads it with `peek`, or
reads the golem's session; the conversation is all there, since the golem never starts over.

### Policy

A golem works under a policy of its own, not under caps, and nothing widens it:

- Read-only: only the tools pi marks `readOnlyHint`, `bash` held to read-only commands, and of the
  `dnd` tool only `peek` and `list`. pi doesn't mark its own read tools (`read`, `grep`, `find`, `ls`,
  `ffgrep`, `fffind`, `tool_search`), so they count as read-only too; `codemode`, which can reach any
  tool, doesn't. The extension sets the active tools to those (`pi.setActiveTools`), and the
  `tool_call` hook blocks anything else as it does for a goblin. The daemon refuses every command of a
  golem but `peek` and `list` as well.
- `bash` is there so a golem can watch CI, MRs and remotes, not only files. Unlike a goblin's
  policy, which blocks what it knows to write, a golem's is an allowlist: each program must be a
  reader that prints what it finds (`cat`, `grep`, `rg`, `jq`, `head`, `sort`, `find`, …, with the
  flags that write a file or run another program barred), or a remote or repo tool used only to read:
  jj and git reads and `fetch`, gh and glab reads and `api` GETs, curl GETs that print, and kubectl,
  aws and the skill CLIs' reads. Nothing may go into a file but `/dev/null`, and what the check can't
  vet is blocked: command substitution, a shell running a script, a program given by path, and
  environment set for a command.
- A locked model: on `model_select` to anything but its model, the extension sets it back
  (`pi.setModel`) and says why.

The daemon tells a golem its policy, its model and its timeout in the `supervision` line, as
a third value beside `free` and `supervised`: the golem's whole record, the one `list` shows too (its maker,
model, prompt, timeout, schedule and deadline), of which the extension reads the model and the timeout.
`pi-window-title` leads a golem's title with 🟡.

### Its end

The daemon closes a golem at the first of:

- its maker, or any other Orc, closing it with `close`
- its maker dying or being closed
- its deadline, `until` after it was made

A golem can't be freed, adopted or resumed: make a new one instead. Closed, it stays listed,
dead, until it's forgotten, like any actor. Its maker is its parent in the tree, so closing the
maker closes it, and the maker's `close` and the footer reach it as they reach a goblin. A golem
whose pi dies on its own tells its maker nothing: it just counts as dead.

## The footer and `/dnd`

On dnd, the footer shows this actor's live goblins (its direct children that aren't dead) as
`🔴 <count>` and its live golems, counted apart, as `🟡 <count>`, under the status key `dnd`.
Each count is left out while it's zero, and both while the daemon is away. The extension
asks `list` again on every connect, after its own `spawn`, `golem`, `close`, `free` and
`adopt`, when a goblin's report or down arrives, and every 10 s for changes made elsewhere.

`/dnd [--cwd DIR] [--name GLOB] [--status S] [--under NAME]` shows the forest `list`
returns through those filters, as the tool takes them, in the transcript, as a `dnd-forest`
entry that pi renders but never sends to the model. Each live actor gets a line of aligned
columns: its name behind its place in the tree (`├─ ` and `└─ ` under its parent, `│  ` carrying deeper
levels) and ⚫ for a root, 🔴 for a goblin or 🟡 for a golem; its status, running in the theme's success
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
