# P43 · Native tasks

A person sends their personal agent many requests at once and loses none. Each request
becomes one or more **tasks**. The agent keeps working until each task is done with a checked
result, and the person sees one list of tasks in the apps. A Basecamp to-do or a Jira issue
is a reference on a task, not a second kind of task.

Native tasks are the personal agent's **ledger** ([personal-agent.md](personal-agent.md),
Decided in P39.5), grown in place. No second store is added. In code and on the wire they
stay `LedgerEntry`; people see them as **Tasks**.

## Decisions

### A task

- A task is a ledger entry. One request can become one task or ten. A task and a session are
  not one to one: a task lists any number of **sessions**, and one session can appear on
  several tasks.
- The new fields are:
  - `from`: the prompt ids of the person's messages it came from
  - `refs`: what it is about. A ref is a Basecamp to-do or Jira issue (tracker and task id, as
    P42's `TaskRef`) or any URL, with an optional title, and is either **completes** (this
    task finishes that item) or **related**
  - `evidence`: what shows it is done
  - `blocked_on`: what it waits for, one of: a session, a question to the person, a **PR**
    (waiting on CI or a review), or a free-text outside wait
- A new status, **open**, means created but not yet worked on. The statuses are open,
  active, blocked, done and dropped.
- **The agent owns its tasks.** It creates, changes and completes them. The person does not
  tick, drop or add tasks in the app: they tell the agent.
- **Native tasks are never created in or mirrored to a tracker.** The only thing herder writes
  to a tracker for a native task is the write-back below.

### Nothing is lost

- The hub knows the prompt id of every message it forwards to the agent. When the turn a
  message started ends and no task names that prompt id in `from`, the hub sends the agent
  **one** note listing those messages: add a task, or answer `(quiet)` when one needs none.
  A burst of messages gives one note. Each message is noted at most once.
- That check only finds a message with no task at all. So the agent's rules require it to
  go through the whole of each message and answer with the tasks it made from it, one line
  each. A request it missed then shows in its reply, where the person can catch it.
- The hub's capture and pick-up notes are **agent notes**, like the notes about sessions. The
  personal agent's chat hides them, as it hides other agent notes and quiet replies.
- The check reads the hub's own records. A compaction or a restart of the agent loses
  nothing.

### The loop

- A task is **idle** only while none of its sessions is running. The end of one of its
  sessions is not a sign that the task is done: the agent gets a note about that session as
  today, and the task stays as it is until the agent changes it.
- An open or active task that is idle, and that has not changed for 15 minutes, brings the agent back to it with a note. The gap then grows to 60 and then 240
  minutes. After the third note the hub sends no more and marks the task **stalled**,
  which the person sees.
- A task blocked on a session, a question or a PR gets no notes and is never marked stalled.
  The agent gets one note when what it waits for moves: the session ends, the question is
  answered, or the PR's state changes (checks finish, a review comes in, it merges or
  closes), as the hub already tracks PRs. A free-text wait gets a note every 24 hours and is
  marked stalled after 3 of them.
- The agent's own changes to a task reset its notes. The hub's own writes do not.

### Done is checked

- `done` is refused unless the task has `evidence`, typed as `pr`, `deploy`, `answer` or
  `other`.
- A `pr` the hub tracks must be merged. Other evidence is taken on trust (see Settled in
  review).

### Questions and answers

The person asks the agent questions, and answers lost in the chat history make them ask
again. So questions are tasks too, both ways.

- **A question to the agent** is a task of kind **question**. When the agent answers, the
  answer is the task's evidence: a short text and its links, readable and copyable on the
  task without opening the chat, with a jump to the full message in the chat. The agent's
  rules make it record every answer this way.
- **A new answer is unread** until the person has seen it on the task or in the chat. The
  hub keeps when the person last saw each task. Answers are found by text search and by a
  filter ("Answers", with "Unread" as a quick filter).
- **A question the agent asks the person** shows under **Needs you** until answered, and can
  be answered right there. The answer reaches the agent as the person's own message, tied to
  that task: it answers the agent's open question (`blocked_on` a question) when there is
  one, or otherwise goes to the agent as a prompt from the person. Either way its prompt id
  joins the task's `from`.
- **From the agent's chat**, the open questions and the latest answers are one step away.
  The chat header has a **Questions** button with a count, just before the inspector, in the
  agent's own chat only. It shows the count only while there are open questions, and opens a
  panel (a sheet on a phone) with the open questions first and the latest answers under them.
  There is no strip above the composer: that space holds the question and approval cards and
  the queued messages. Agreed with the chat-layout work (P39.15 to P39.17), and built on its
  header in #1409.
- **No secrets in answers.** An answer or reply that looks like a secret, a login code or a
  token is refused, as personal memory facts are, and the agent's rules say to point to
  the hub secret instead.

### Write-back to the tracker

When a task is **done** (its evidence checked), herder updates each ref marked **completes**:

- **Basecamp:** it completes the to-do. **Jira:** it moves the issue to its done status. It
  then adds one short comment from a fixed template (below).
- Only on a verified done: never on dropped, stalled or blocked. It needs a checked merged
  `pr` or a `deploy` URL as evidence. At most once per task and ref, also across retries and
  restarts (states and retries under Settled in review).
- Not for a ref that is only related. When several tasks complete one item, only the last of
  them to be done writes back.
- Through the person's own tracker connection (P42's "your connection"), with its
  permissions. herder never uses the project connection for this.
- When it fails, when the person has no connection to that tracker, or when Jira's done
  transition is missing or ambiguous (none, or more than one into the done category), herder
  leaves the item alone and shows why on the task.
- The comment is the fixed template `Done: <link>`, with the checked PR's or the
  deploy's `https` URL. Nothing the agent wrote goes into it: no goal, result, session id,
  note or transcript text. A link on the hub's own public address (an artifact) is refused as
  a deploy URL.
- Tests use fake trackers only, never a real client's items.
- This replaces, for native tasks only, P42's rule that herder never completes a tracker
  item. P42's own runs keep their comments and hand-back.

### Migration

- A store migration adds the new columns. Existing entries keep their status, get empty
  `from`, `refs` and `evidence`, and their session becomes the first of their `sessions`.

### One list of tasks

- The Tasks screen (P42.8) becomes **one list**: the person's native tasks, plus tracker items
  that no task that is not dropped references as **completes**. A tracker item shows its
  source (Basecamp or Jira). One that a task completes shows only as that task's reference,
  never as a second row.
- **Start** on a tracker item: see "Start, with and without a personal agent" below.
- Each task shows its status, sessions, references, evidence, the message it came from, and,
  where set, stalled or a write-back that did not happen and why. There is no tick, drop or
  add in the app.
- **A redesign, not a section.** The owner found the current task views hard to work with.
  The screen is designed around what the person needs at a glance: needs my attention
  first, then being worked on, then waiting and on what. Finished is folded away.
- **Filters:** status, project, source (native, Basecamp, Jira) and assigned to me, plus text
  search. They combine, show counts, are easy to clear and are remembered between visits.
  Grouping and sorting are designed with them.
- **Rows:** title, state, project, source, session and PR state, and age.
- **Detail:** the origin message, references, evidence and what blocks the task, with one
  step to the session, PR or tracker item.
- It covers empty, loading, error and offline states, keyboard use on desktop, and a phone
  layout of its own. Where a task points to the personal agent, it uses the agent's mark
  from the sidebar and chat.
- A mockup with made-up data, desktop and phone, is approved by the owner before the UI is
  built.
- Mac, iPhone and Linux. The web is `todo` until P40 picks it up.

### Push

- The person gets a push notification when a task **stalls**, or becomes **blocked on them**:
  a question or decision of theirs, or an approval only they can give. One push per
  occurrence; it opens that task. No push for any other change.

### Settled in review

An independent review of this spec settled these. They override anything above that reads
otherwise.

**Older peers**
- `open` goes on the wire as status `active` plus `open: true`, so an older peer reads it as
  active. The old `session` field stays on the wire as the first of `sessions`.
- An older peer's edit of an open task turns it active, which is intended: it is being
  worked on.
- New peers always send `tasks: true` on an entry. When a put has no `tasks` mark (an older
  agent host or app), the hub keeps the stored new fields (`sessions` beyond the first,
  `from`, `refs`, `evidence`, `blocked_on`, `kind`, `answer`) and takes only the old ones from
  it. So an older peer never wipes them.
- `done` from an older peer passes the evidence check when its `prs` list holds a merged PR,
  which then becomes its evidence.

**Evidence is typed**
- Evidence is a list of `pr` (a URL), `deploy` (a URL), `answer` or `other` (text).
- The hub checks a `pr` that it tracks: it must be merged. A PR it does not track, and every
  other kind, is taken on trust.
- Write-back needs a checked merged `pr` or a `deploy` URL. A task whose only evidence is an
  answer or other text writes nothing to the tracker, and neither does a `question` task.
  When a done task with a **completes** ref writes nothing for this reason, the task says so
  ("not completed in Basecamp: no merged PR or deploy"), so the person sees the item is still
  open there.

**The write-back comment**
- The comment is a fixed template: `Done: <link>`, where the link is the checked
  PR's or the deploy's `https` URL. No goal or other text the agent wrote, no `herder://`,
  session or artifact link, and no answer text go into it. The PR itself says what was done. The comment names no product, since clients may read it.
- Each write-back has a state: pending, made, or failed with a reason. herder completes the
  item first and comments only when completing worked.
- A failure that may pass (unreachable, 5xx, rate limit) is retried up to 3 times within an
  hour, then shown as failed. A refusal (4xx, no connection, a missing or ambiguous Jira
  transition) is shown at once.
- A write-back still pending after a hub restart reads the item first: if it is already
  complete, it is recorded as made and no comment is posted. Posting at most once wins over
  posting at least once.
- **Shared items:** when several tasks complete one item, the last of them to finish as done
  writes back. Dropped tasks do not count as unfinished. If every other one is dropped, the
  done one writes back. If all are dropped, nothing is written.
- An item that a P42 run already wrote back to (posted its PR and handed back) gets no native
  write-back.

**The loop**
- The 15-minute timer starts at the later of the agent's last change to the task and the end
  of its last session.
- Only the agent's own changes reset the notes and clear `stalled`. The hub writing `stalled`
  or a write-back state changes nothing.
- A free-text wait gets a note every 24 hours, and stalls after 3 of them, like the others.
- The hub watches every session of a task that is open, active or blocked. This replaces
  P39.6a's "active or blocked entry" rule.
- The hub sees an answer only when it is given through Needs you or to a question the agent
  asked with its CLI's question prompt (the journal's `question_asked`, answered by id). An
  answer the person writes in the chat counts once the agent unblocks the task.
- The "blocked on you" push fires for `blocked_on` a question. A session's approval waiting on
  the person already reaches them through Needs you, as today.

**The list**
- A tracker row is hidden while a task that is not dropped references the item as
  **completes**. A related ref does not hide it.
- **Start** is the one way the person makes a task in the app.
- The hub decides the path inside `start_task`, so every client, older ones included, gets
  it. When the person has a running personal agent, it creates the native task and sends the
  agent a note about it. Otherwise it makes P42.6's hand run.
- The one list replaces P42.8's two sections and their grouping.

**Caps and store**
- The ledger cap rises from 500 to 2000 entries (`MAX_LEDGER_ENTRIES`). Nothing is pruned on
  its own.
- P43.2 keeps its note and backoff state in a hub-store table of its own, so that a restart
  sends no note twice.
- The web is `todo` under P40.15 (#1361).

### Start, with and without a personal agent

The owner decided:

- **With a personal agent:** Start on a tracker item creates a native task that completes
  the item and hands it to the agent. "With" means the hub's Personal agent integration is on
  and the person has an agent. An agent that is briefly away or being placed again still
  counts: the note about the new task waits on the hub, as notes do (P39.10).
- **Without one:** Start stays a P42.6 hand run, and P42's agent tasks stay hub runs. Each
  item shows as one row in the same list, with its run state, and only once, even when it is
  both assigned to the person and an agent task (P42.6's rule).
- Start works with the Personal agent integration off, and never switches it on.
- When the agent is turned on later, runs already started finish as they are and are not
  duplicated as native tasks.
- **The reply:** `start_task` always answers `task`, a `TrackerTask`, so older apps keep
  reading it. On the agent path its state is `queued` and its new `entry_id` (with
  `#[serde(default)]`, in P43.1) names the native task.
- **No duplicates:** `start_task` is refused with `conflict` while a task that is not dropped
  completes the item, as P42.6 refuses one with a run going. Older apps, which still list the
  item, get the same refusal.
- While a native task that completes an item is open, active or blocked, `list_tasks` reports
  the item as `running` with that task's `entry_id`, so older apps show it as under way, not
  startable.
- The hub makes the choice in one place, in `start_task` (built in P43.2), so it is easy to
  change. The apps show the row that comes back.

## Decided in P43.1

Names, as in `herder-protocol`. Nothing bumps `PROTOCOL_VERSION` or `REPLICATION_VERSION`;
every new field is optional on the wire.

**What the agent puts: `LedgerEntrySpec`**
- `sessions: Vec<LedgerSession>`, first the main one; `from: Vec<PromptId>`;
  `refs: Vec<LedgerRef>`; `evidence: Vec<LedgerEvidence>`;
  `blocked_on: Option<Box<LedgerWait>>`; `kind: LedgerKind`;
  `answer: Option<Box<LedgerAnswer>>`; `tasks: bool`. Beside them stay the goal, status,
  decisions, PRs and open questions. `blocked_on` and `answer` are boxed only to keep the
  type small; the wire does not see it.
- `LedgerStatus` gains `open`. `LedgerKind` is `work` (the default) or `question`; a kind
  newer than the build reads as `work`.
- `LedgerRef { target, role, title }`. `target` is a `LedgerRefTarget`: `task`, a tracker
  item as P42's `TaskRef` names it (`tracker`, `task_id`, `url`), or `url`, any web page; on
  the wire it is the ref's `task` or `url` field. `role` is a `LedgerRefRole`, `related`
  (the default) or `completes`; only a `task` ref that completes is ever written back. A role
  newer than the build reads as `related`, so it is never written back, and a ref the build
  cannot read at all (another target, or a tracker it does not know) is left out of the list
  rather than failing the entry.
- `LedgerEvidence` is tagged by `kind`: `pr` (`url`), `deploy` (`url`), `answer` (`text`) or
  `other` (`text`).
- `LedgerWait` is tagged by `kind`: `session` (`session_id`, `host_id`), `question`
  (`session_id`, `question_id`: a question the agent asked its person), `pr` (`url`) or
  `text` (`text`).
- **A question wait names its session.** `session_id` is the session whose journal asked it,
  and is required. Question ids are numbered per CLI process (`question-1` in every
  session), so the id alone would wake the wrong tasks and let `reply_to_task` answer the
  wrong question. Required, not optional, as no released peer has `LedgerWait`. The
  `ledger` tool lets the agent leave it out of a question it asked itself, and the host
  fills in the agent's own session, as `tasks: true` is filled in.
- A `LedgerEvidence` or `LedgerWait` kind newer than the build reads as `unknown`, so a later
  kind breaks no peer from P43.1 on.
- `LedgerAnswer { text, links, turn }`. **The jump to the full message** is
  `turn: Option<LedgerTurn { session_id, turn_id }>`: the agent's turn whose reply holds the
  answer. The journal resolves a turn to its items, and the agent's host knows the turn the
  `ledger` call runs in, while the reply's own item id does not exist yet when the agent
  records the answer. The host fills it in (P43.2).
- `MAX_LEDGER_ENTRY_BYTES` counts every text and id a task holds, and one byte more for each
  item of its lists, so that no list grows without bound, even with empty items
  (`LedgerEntrySpec::text_len`).
- Text the person sees and may copy is refused with `bad_request` when it looks like a
  secret: the answer and its links, evidence, and the `pr` or `text` a task waits for.
- `MAX_LEDGER_ENTRIES` is 2000. At 16 KiB each, a full ledger would not fit in the one
  WebSocket message (16 MiB at most) that lists it, and the host reading it would lose its
  hub connection. So `MAX_LEDGER_BYTES`, 4 MiB, caps the text of the whole ledger, counted
  as `text_len` counts each entry, leaving room for the answer's JSON and escaped text. A put
  that grows the ledger past it is refused with `bad_request`, as one past 2000 entries is.
  A put that does not grow it is kept, so that a ledger from before the cap, which may hold
  more, can still finish its tasks while the agent trims it.

**What the hub writes: `LedgerEntry`**
- `stalled: bool`.
- `write_backs: Vec<LedgerWriteBack { task: TaskRef, state }>`, one per completes item the hub
  set out to finish. `state` is a `LedgerWriteBackState`: `pending`, `made` (`at`) or
  `failed` (`reason`, for the person). An item not tried yet has none. A write-back the build
  cannot read (a newer state or tracker) is left out rather than failing the entry.
- `answered_at` and `seen_at`, both `Option<Timestamp>`. `LedgerEntry::unread()` is true while
  `answered_at` is later than `seen_at`, or, with no `seen_at`, while it has `answered_at` or
  an answer.
- A `put_ledger_entry` leaves all of these as they are.

**Older peers on the wire.** Hosts and apps from before P43.1 fail on a status they do not
know, and an old host's replication drops its hub connection on any message it cannot read.
So `LedgerEntrySpec` has a wire form of its own:
- `session` is still sent, as the first of `sessions`. A reader takes `sessions`, and
  `[session]` only from a peer that sends no `sessions` and no `tasks` mark, an older one; an
  agent that empties `sessions` but leaves the copied `session` has no sessions.
- An **open** task goes as `"status": "active"` with `"open": true`. An older peer reads it
  as active; a newer one as open. `open` counts only with `active`: an agent that copies an
  open task and sets it done leaves `open` behind, and it is read as done.
  `"status": "open"` is read too.
- Every spec this build sends carries `"tasks": true`, whatever its `tasks` field says.
  `tasks` is false only on a spec read without it: an older peer's put. For such a put of an
  existing task the hub keeps the stored `sessions` after the first, `from`, `refs`,
  `evidence`, `blocked_on`, `kind` and `answer`, and takes the goal, status, decisions, PRs,
  open questions and first session from the put. An older peer that sets an open task's
  status leaves it active, which is meant: it is being worked on. The agent's own `ledger`
  tool input may leave `tasks` out, because its host sends the spec on to the hub as from a
  peer that knows tasks.
- The agent reads its ledger (`ledger` `list`) as it writes it: an open task as
  `"status": "open"`, without `open`, `session` or `tasks`. Then an agent that copies an
  entry, changes it and puts it back says what it meant. An older peer's put that the hub
  merges is checked against `MAX_LEDGER_ENTRY_BYTES` again.

**Start**
- `TrackerTask` gains `entry_id: Option<LedgerEntryId>`, with `#[serde(default)]`: the
  person's native task that completes the item, as `start_task` and `list_tasks` report it
  ("Start, with and without a personal agent" above), and absent when there is none. Nothing
  else in `start_task`'s wire shape changes. Filling it in is P43.2's.

**Commands**
- `mark_task_seen { entry_id }` and `reply_to_task { entry_id, text }` are client commands
  for owners and members, on the sender's own ledger. A host carries both as
  `personal_agent_command`, as it carries the other ledger commands; a daemon that is not a
  hub answers `unsupported`. Both answer `ledger_entry`.
- `mark_task_seen` is done here: it sets `seen_at` to now.
- `reply_to_task` is defined here and refuses empty or secret-looking text with
  `bad_request`, and a task not in the sender's ledger with `not_found`. It then answers
  `unsupported` until P43.2 carries the reply to the agent (answering its open question, or
  as a prompt) and adds its prompt id to `from`.
- The hub carries a reply to the agent's host as `HubMessage::TaskReply(TaskReply)`:
  `request_id`, `person`, `session_id` (the agent's), `entry_id`, `text`,
  `question_id: Option<QuestionId>` and `prompt_id`, which the hub picks. The host gives it to
  the agent as from the person: as the answer to `question_id`, a question asked in that
  session, while it is open,
  and otherwise as a prompt queued under `prompt_id`, as an `AgentPrompt` from a bot goes.
- The host answers `HostMessage::TaskReplyResult(TaskReplyResult { request_id, outcome })`.
  `TaskReplyOutcome` is `taken { answered }`, where `answered` says it answered the question
  rather than going as a prompt, or `refused { reason }`, a reason for the person. An outcome
  newer than the build reads as `unknown`, rather than failing the message.
- Both are new message types. A host or hub from before P43.1 skips them through its
  `Unknown` variant, so it does not lose the connection. What the hub does when no answer
  comes is P43.2's. `AgentPrompt` is not reused, because its
  `thread` is required, and an older host fails to read one without it.
- P43.1 defines the messages only: the hub sends no `TaskReply` and ignores a
  `TaskReplyResult` until P43.2.

**Hub store**
- The migration remakes `ledger_entries`, because the check on `status` changes. `sessions`,
  `from_prompts`, `refs` and `evidence` are JSON lists; `blocked_on` and `answer` are JSON or
  `NULL`; `kind` is `work` or `question`; `stalled`, `answered_at` and `seen_at` are the
  hub's. An existing entry keeps its status and rowid, its session becomes `sessions[0]`, and
  the rest starts empty, `work` and not stalled.
- Deleting an entry and its write-back rows is one transaction.
- `ledger_watchers` finds a session among any of an active or blocked entry's sessions.
  Watching open tasks too ("The loop" above) is P43.2's.
- **At most once.** `ledger_write_backs` holds one row per entry and tracker item, keyed by
  the entry, tracker and task id.
  - `HubStore::begin_write_back` writes the row, as `pending`, before the tracker is called.
    It answers true only the first time, across retries and restarts.
  - `end_write_back` records `made` or `failed`, once.
  - A pending row is never begun again. Retrying a failure that may pass, and reading the
    item after a restart, are P43.4's, working from the pending rows.
  - Deleting an entry deletes its write-back rows.
- `set_ledger_stalled`, `set_ledger_answered` and `set_ledger_seen` write the hub's fields.

**Left to P43.2 and P43.4**
- The hub does not yet trim `blocked_on`, check a ref or require evidence for `done`.
- It does not yet fill in an answer's `turn` or set `answered_at`.
- Write-backs are recorded per task and item. Which of several tasks that complete one item
  writes back ("Shared items" above) is P43.4's to decide before it begins one.
- A `LedgerStatus` newer than P43.1 would fail older peers again; a later status needs a
  wire note like `open`'s.
- The write-back itself and the pushes are P43.4's.

## Decided in P43.3

- **Which hubs, and when.** Tasks asks every connected hub this device is on with both
  `list_ledger` (the person's native tasks) and `list_tasks`, at the times P42.8 set. A hub too
  old for either lists none of it; one that fails says so over the list, which keeps what it
  listed before.
- **Sections.** **Under way** (native tasks open, active or blocked, in the order their hub
  lists them), then P42.8's **Assigned to me** and **For the agent** (by herder project,
  unlinked tracker projects last), then **Done** (done and dropped native tasks, last changed
  first; only when there are some). The For the agent section is how P42's agent tasks stay
  marked "For the agent". Each tracker row now starts its status with its tracker
  ("Jira · New · WEB"), beside its logo, to mark its source.
- **Referenced items.** A tracker item that any listed native task references, in either role,
  shows only as that task's reference, never as a row. They are matched by tracker and task
  id, across hubs.
- **A native task's row** shows its goal, its status as a dot and word (red when stalled), and
  under the goal "Stalled", what it waits on ("Waits on a pull request", "Waits on your
  answer", "Waits on a session", "Waits on <text>"), "Tracker not updated" when a write-back
  failed, and the hub when there are several. Opened (an expander on Linux, a disclosure on
  Mac and iPhone), it lists each failed write-back with its reason, its sessions (Open opens
  one in herder), its references with their role (Completes or Related), with a tracker item's
  title and state from its listing, its evidence (a link opens), and where it came from.
- **From.** There is no way yet to open the personal agent's chat at one message, so a task
  says "From your message in the agent’s chat" (or "From 3 of your messages …"), with "Tell the
  agent there to change this task". It links to no message.
- **Read-only.** Nothing on a native task sends a command: the apps never send
  `put_ledger_entry` or `delete_ledger_entry`.
- **Start** is unchanged from P42.8 (`start_task`, a hand run) until the open question is
  answered. What it sends is one function in each app (`start_command`, `startCommand`).
- **A project's filter** shows its tracker items and the native tasks that reference one of
  them. **A project's count** keeps its meaning: its agent tasks that are new, queued or
  running, referenced or not.

## Work items

| Item | Scope |
| --- | --- |
| [P43.1 · [CONTRACT] Tasks in the ledger](https://github.com/herder-sh/herder/issues/1380) | `LedgerEntrySpec` gains `sessions`, `from`, `refs` (tracker item or URL, completes or related), typed `evidence`, `blocked_on` (session, question with its session, PR or text), `kind` (work, question), `answer`, the `tasks` mark and status `open` (on the wire `active` plus `open: true`). `TrackerTask` gains `entry_id`. `LedgerEntry` gains `stalled`, per-ref write-back state (pending, made, failed), `answered_at` and `seen_at`. Commands `mark_task_seen` and `reply_to_task`. Cap 2000. All compatible with older peers. Hub store migration and the write-back record. |
| [P43.2 · The hub keeps the agent on its tasks](https://github.com/herder-sh/herder/issues/1381) | The uncovered-message note, the stalled-task notes with backoff (idle only when no session runs), the blocked wake-up including PR state changes, the rule to list a message's tasks back to the person, both notes hidden as agent notes, the done check, keeping new fields from older puts, question tasks and their answers, `reply_to_task` forwarding, refusing secret-looking answers, its own note-state table, `start_task`'s choice between a native task and a hand run, and the agent's rules and `ledger` tool text. |
| [P43.3 · Redesigned Tasks screen: one list with filters](https://github.com/herder-sh/herder/issues/1382) | An audit and an approved mockup first, then a redesigned Tasks screen with filters, on Mac, iPhone and Linux: native tasks and tracker items no task completes, Start (a native task with a personal agent, else P42.6's hand run), read-only for the person; question tasks with unread answers and the Answers filter, replying from Needs you, and the Questions button in the agent's chat header, with their `docs/screens.toml` entries. |
| [P43.4 · Write-back to trackers and task pushes](https://github.com/herder-sh/herder/issues/1395) | Completing and commenting on **completes** refs on verified done, once, through the person's connection; the stall and blocked-on-you pushes. |
