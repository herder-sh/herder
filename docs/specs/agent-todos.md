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

## Decided in P43.2

- **Which messages.** Those the hub forwards from Slack and Telegram, and those the person
  types in the app: a `user_message` of the agent's main conversation whose `by` is the
  person the agent is for, as its journal replicates, keyed by the item's id (the prompt's
  id). Not the session's first message, the hub's own prompt that starts the agent, nor the
  daemon's follow-ups and agent notes. The hub follows each batch's turn starts and ends in
  order, in one task, so a turn's start is kept before its end is taken. It keeps how far it
  followed each session (`todo_followed`), and on start follows the agent sessions' events
  after that, so a batch acked just before it stopped is not lost; agent sessions already
  there when the table came start at their last event; only agents' sessions are followed
  for turns (any session's `question_answered` is). A turn that failed as `limit_reached`,
  `unreachable` or `auth` has not ended: the session fails over, waits for the limit to reset,
  or puts the prompt back until the account is logged in, and the retry answers the same
  message. The journal does not say whether it was retried, so one that was not ends with
  the session's next turn, or is checked a day after it was sent. A turn the person stops (`turn_interrupted`) lets its messages go without a note.
- **Agents on older hosts.** An agent whose ledger puts come without the `tasks` mark runs on
  a host from before tasks, which fills in no `from`; the hub lets its messages go instead
  of noting them all back. It learns this from the puts, in memory: a hub records no host's
  version.
- **How the agent knows a message's id.** It never sees one in the text. A task the agent
  adds (`ledger put` with no `entry_id`, and `start_session` or `promote`) while it answers a
  person's message gets that message's id in `from`, unless the agent gives `from` itself: the
  host reads its own journal back, as far as the turn's start, for the last person's message
  whose turn has not ended. A
  capture note lists the messages' ids, for the agent to name in `from`.
- **What the hub keeps.** `agent_prompts` in the hub's database: each message, the
  agent session it went to, its first 300 characters, and how far its turn got (`sent`,
  `started`, `ended`). The hub moves it along as the agent's journal replicates, by the item's
  id, from its own records rather than from the agents it knows of, so a restart loses
  nothing. A message that started no turn of its own (refused, or the answer to a question)
  is forgotten.
- **When it checks.** Once none of the messages forwarded to the agent waits for its turn to
  start or end, so a burst gives one note: when a turn ends, and every 5 seconds. A message
  sent to an agent that is no longer the person's (it moved), whose turn did not start
  within an hour (`STALE`), or whose turn started but has not ended a day after it was sent
  (`RUNNING`: a long turn, or one waiting for a limit to reset), counts as ended. Each message checked is forgotten, so it is
  noted at most once; the note is kept (`agent_notes`) before the messages are forgotten, and
  keyed `herder-capture:<first message id>`.
- **Idle.** A task's session runs while it is `running` or `waiting_for_capacity`, as the
  hub's index has it (where the session is now, whichever machine). An idle task's wait is
  counted from the latest of its own `updated_at`, its sessions' `updated_at` and the last
  note, so a session that just stopped restarts the wait. An open or active task with no
  sessions is idle.
- **Stalled.** The third note marks the task stalled (`LedgerEntry.stalled`, through
  `set_ledger_stalled`), and says so. A `put_ledger_entry` of the task clears it. What the
  hub told the agent about each task (the notes sent, the last note's time, whether a blocked
  one was woken, the PR's state as first seen) is `todo_watch` in its database, counted from
  the entry's `updated_at`: any change starts it afresh. The same task put again (an
  identical spec) is no change: the hub keeps the stored entry, `updated_at` included.
- **Blocked wake-ups**, once per change of the task, also when what it waits for had already
  moved when the hub first looked:
  - a session: once the session no longer runs;
  - a question: when its `question_answered` replicates in the session the wait names (question
    ids are per session), or as soon as the hub sees it was answered there before; the agent's
    host fills in the agent's own session when the agent leaves it out;
  - a PR: merged or closed when the hub first sees it, or, after the hub records its state,
    checks and review, when its state or review changes, or its checks change to anything but
    running (a new push restarting them is not a move).
- **Every blocked task** is also a reminder: a note every 24 hours to look at it again,
  counted from the task's last change and the last note, and the third marks the task
  stalled, as for an idle one. A PR no session of the hub tracks gets only these.
- **How many notes.** A person's agent gets at most 3 notes about tasks from one look, and at
  most 10 reminders an hour. A note over either limit waits for a later look, with nothing
  about its task changed; tasks noted fewest times, then longest ago, go first, so none waits
  forever. A deferred reminder still records a PR's state as first seen. The hub saves what
  it told the agent only after the notes are kept. A person removed from the hub gets none,
  and one person's failing look holds up nobody else's.
- **A busy machine.** A host whose agent's prompt queue is full refuses a note as `host_busy`
  (retry in 60 s) instead of dropping it; the hub keeps it and sends it again then.
- **Sessions of open tasks** are watched too: `ledger_watchers` takes open, active and
  blocked tasks.
- **Hooks for P43.4.** Each look at the tasks reports those that just stalled, and those that
  just became blocked on a question to their person (once per question, which outlives other
  changes to the task: `todo_watch.asked`). `PersonalAgents::task_stalled` and
  `task_needs_person` take them; they only log until P43.4 pushes from them.
- **Notes** are agent messages like the notes about sessions, so the agent's chat hides them
  as it hides those. Each is from the task's first session, else from the agent's own
  session, so the agent's answer goes to the thread the work was started from, and keyed
  `herder-task:<entry>:<updated_at in ms>:<n>`, or `…:wake`.
- **The hub's checks on `put_ledger_entry`:**
  - a blocked task needs `blocked_on`; a task of any other status has it cleared. A session
    wait names its session and machine, a question wait its question, a PR wait a PR's URL
    (`https://…/pull/<n>`), and a text wait some text; `unknown` is refused;
  - a ref's `url`, or its tracker item's `task_id` and `url`, is never empty; titles,
    evidence and text waits are put on one line;
  - `done` needs `evidence`, and each `pr` in it that a session of the hub tracks must be
    merged, by the state the hub's index holds (merged if any session saw it merged). A PR
    the hub tracks in no session cannot be checked, and passes: the hub cannot know its state,
    and refusing would block work done outside herder. A `pr` must be a pull request's URL;
    `answer` and `other` text is put on one line, and empty text dropped;
  - an answer, its links, and `answer` or `other` evidence that look like a secret are
    refused, as memory facts are.
- **Older peers' puts** (no `tasks` mark) keep the stored `from`, `refs`, `evidence`,
  `blocked_on`, `kind` and `answer`, and the stored sessions after the one they send (all of
  them when they send none). Their blocked task need not say what it waits for: it is never
  nudged nor woken. Their `done` with no stored evidence takes the first PR in `prs` that the
  hub tracks as merged as its `pr` evidence, and is refused without one. The entry kept is
  marked `tasks` again.
- **`answered_at`** becomes the put's time whenever a put brings an answer whose text or
  links differ from the stored one's; the same answer from another turn, or an older peer's
  put, which keeps the stored answer, is not new.
- **`answer.turn`** is filled by the agent's host when the agent leaves it out: the agent's
  turn that runs while it puts the answer, whose reply holds it in full.
- **`reply_to_task`** is checked by the hub (empty, secret-looking, not the sender's task),
  then carried with P43.1's `task_reply` to the machine the person's agent runs on now. A task
  blocked on a question the agent asked in its own session sends its `question_id`, and the
  host answers that question as the person while it is open; otherwise (another session's
  question, or one that closed) the host queues the reply as the person's prompt under the
  hub's `prompt_id`, as "(About my task <entry>) <reply>". Only the machine the reply went
  to settles it. The host takes it beside its other messages, as the hub does on its side. Once the host took it, that id joins the
  task's `from` (unless that would take the task over its cap: the reply still went), without
  changing `updated_at`: a reply is the person's, not the agent's, so
  the reminders go on as they were. An agent that is away, or a host that refuses or does
  not answer within 60 s (an older host skips `task_reply`), is answered `unavailable`: the
  agent's machine needs updating or is away.
- **`start_task`** (in `hub/tasks.rs`, the one place the choice is made; the check and the
  put are one store call, so two devices pressing Start at once make one task):
  - a tracker item that a native task that is not dropped completes, anyone's, is refused
    with `conflict` on either path;
  - the agent path is taken when the Personal agent integration is on and the person is on
    the hub, so the hub keeps an agent for them, away or being placed again included. A run
    of the item still going is refused with `conflict` there too, so turning the agent on
    never duplicates it. Otherwise P42.6's hand run, unchanged;
  - on the agent path the hub puts the native task itself: open, `work`, the item's title as
    its goal, one `completes` ref to the item with its title, `tasks: true`, no herder project
    needed. It answers `task` with state `queued` and the new task's `entry_id`;
  - the agent gets a note keyed `herder-task:<entry>:<ms>:start`, "Started: <goal>", which
    waits on the hub while the agent is away. An agent that never ran yet gets none: the
    open task's reminders bring it to it;
  - `list_tasks` reports an item that an open, active or blocked native task completes as
    `running`, with that task's `entry_id` only to the person whose task it is; a queued
    tracker item that a native task completes is not started again by the agent path.
- **Tests** move the hub's clock ahead (`Server::agent_clock`) instead of waiting.

## Decided in P43.5

The owner approved a **kanban board** for the Tasks screen (the v3 mockup) on 2026-12-28. It
replaces "One list of tasks" above wherever they differ. P43.5 is the contract and the hub side
it needs. Names, as in `herder-protocol`. Nothing bumps `PROTOCOL_VERSION` or
`REPLICATION_VERSION`; every new field is optional on the wire.

**Stages**
- The columns are **To do** (`open`), **Working** (`active` and `blocked`), **Checking** and
  **Done** (only today's on the board). Dropped tasks are hidden.
- `LedgerStatus` gains `checking`: the work is finished, and a *separate* checker session is
  checking it against its criteria. On the wire it is `"status": "active"` with
  `"checking": true`, as `open` is (Decided in P43.1). An older peer reads it as active, and
  an older peer's edit sends it back to active. `"status": "checking"` is read too. `checking`
  counts only with `active`. The agent reads and writes it as `"status": "checking"`.
- The hub keeps it as status `active` with a `checking` column, so the table's status check
  stays as it is. `ledger_watchers` and the reminders treat it as active: a checking task nobody
  checks brings the agent back to it.

**Acceptance criteria**
- `LedgerEntrySpec.criteria: Vec<LedgerCriterion { text, state, evidence }>`.
  `LedgerCriterionState` is `pending` (the default), `passed`, `failed` or `needs_person`. A
  state newer than the build reads as `pending`, so it never counts as passed. `evidence` is
  one optional line ("Test streaming_keeps_spaces passed").
- The agent writes the text. **Only a checker records states and evidence.** On a put, the hub
  keeps what was found for a criterion whose text is unchanged, starts a new or changed one
  pending, and drops the states the agent sends. A task entering `checking` starts every
  criterion afresh and clears `checked_by`.
- `checking` needs criteria and evidence: the worker names its evidence when it finishes.
- `done` on a task with criteria needs every one passed, with `checked_by` set to a session
  that is not among the task's `sessions`. Otherwise `bad_request`.
  A put never leaves criteria behind (`bad_request`), unless it drops the task. The agent can
  rewrite a criterion, which then starts pending, but a task can't lose its criteria on the
  way to done.
- **Recording.** `record_task_check { entry_id, session_id, results: [LedgerCheckResult {
  index, state, evidence }], finished }`. Only a host carries it, as a
  `personal_agent_command`, naming the session that called its `check` tool. A client's own is
  refused with `forbidden`. A hub that takes it says `task_checks: true` in its `HubHello`;
  a host sends none to a hub without it, which would fail the whole message and drop the
  connection, and tells the checker to update the hub. The hub refuses:
  - a task that is not checking, or that has no criteria (`bad_request`);
  - a session that is one of the task's own (`forbidden`);
  - an index it does not have, or a `pending` result (`bad_request`);
  - evidence that looks like a secret (`bad_request`).
  Otherwise it sets `checked_by` to that session. Results can come in as the checker goes,
  which the board shows live.
- **Finishing** (`finished`) needs a result for every criterion, then:
  - one that needs a person leaves the task checking, for its person;
  - otherwise, one that failed sends it back to active and counts a failure
    (`check_failures`);
  - otherwise, all passed makes it done. While a PR the hub tracks among its evidence is not
    merged, it stays checking: "ready to merge". The agent sets it done once the PR merges,
    which the done rule allows because a separate checker passed every criterion.
  - The hub tells the agent how the check ended with a note, keyed `herder-task:<entry>:<ms>:check`.
- The checker's write is a change of the task: it moves `updated_at`, so the task's reminders
  start afresh.
- `LedgerEntry` gains, written by the hub, `checked_by: Option<SessionId>` and
  `check_failures: u32`. A reply from the person (`reply_to_task`) sets `check_failures` back to
  0: they answered.
- **The `check` tool** is given to every session except a personal agent, so the agent cannot
  check its own work. It has two actions:
  - `read { entry_id }` reads one task of the person the session acts for: as `acts_for`
    finds them, its prompter, or for a helper its primary's;
  - `record { entry_id, results, finished }`.
  The checker is any session the agent starts for it, a helper (`spawn`) or a visible session,
  as long as it is not in the task's `sessions`. The agent's rules and its `ledger` tool text
  say to write criteria and an area, set `checking` with evidence, and start a checker told to
  `check` the task.

**Needs you**
- An overlay on the stages, computed by `herder_client_core::needs_you(&LedgerEntry) ->
  Option<NeedsYou>` (FFI `task_needs_you`), first match wins:
  1. `Question { question }`: blocked on a question to the person (its latest open question).
  2. `NeedsPerson { criterion, evidence }`: checking, with a criterion only a person can judge.
  3. `ChecksFailed { failures, criterion, evidence }`: `check_failures` is 2 or more.
  4. `ReadyToMerge { checks, pr }`: checking, every criterion passed by a checker, with the PR
     given as its evidence.
  5. `Stalled`.

  A done or dropped task never needs its person.
- `task_stage(&LedgerEntry) -> Option<TaskStage>` (`ToDo`, `Working`, `Checking`, `Done`;
  none for dropped) and `check_count(&LedgerEntry) -> CheckCount { passed, total }` (FFI
  `task_stage`, `task_check_count`) are beside it. The card's wording is the app's.

**Project areas**
- `ProjectArea { area_id, name, default, archived, links: Vec<AreaLink> }`. `AreaLink` is
  tagged by `kind`: `basecamp_list { list_id }`, `jira_component { name }` or
  `jira_label { name }`. A link the build cannot read is left out. At most `MAX_PROJECT_AREAS`
  (50) per project, names of at most `MAX_AREA_NAME_CHARS` (40), unique in their project
  ignoring case.
- `list_project_areas { project_id }` (owners and members) and
  `change_project_area { project_id, change }` (owners only, like task sources) both answer
  `project_areas { project_id, areas }`, archived areas included, in order. `ProjectAreaChange`
  is tagged by `change`: `add`, `rename`, `move` (to a position), `archive`, `restore`,
  `set_default` and `set_links`.
- Exactly one area that is not archived is the default while any is not:
  - the first area added is the default;
  - the default is archived only as the last area, and then its tasks are in none;
  - a restored area becomes the default when no other area is;
  - an archived area is never the default.
- Archiving moves the area's tasks, anyone's, to the default in the same transaction.
- A place (a list, component or label) routes to one area per project (`conflict`
  otherwise).
- Areas are served by command like task settings, not replicated: the hub keeps them in its
  own `project_areas` table (schema version 18).
- `LedgerEntrySpec.area: Option<AreaId>`. A put naming an area that does not exist, or one
  that is archived, is refused. A put from a peer before P43.5 keeps the stored criteria and
  area: a newer peer's put says `checks: true`, as `tasks: true` marks a peer from P43.1 on.
  A ledger task names no project, so the hub doesn't check that its area is its project's.
- **Routing.** `TrackerTask.area_id` is the area a tracker item goes into: the first area, not
  archived, that links its Basecamp to-do list, or one of its Jira components or labels. Failing
  that, the project's default. Absent while the item has no herder project, or that project has
  no areas.
  - The hub reads the place as it lists items: a to-do's parent (its list, or a group within a
    list), and an issue's components and labels. Jira's list fields gain `components`.
  - A picked task keeps its place (`picked_tasks.place`); one picked before this has none, and
    goes to the default.
  - `start_task` gives the native task it makes that area.
- A to-do in a group of a list routes by the group's id, which a list link does not match. It
  goes to the default until an area links the group.
- The board's lanes by project under All projects need no contract: they come from each
  task's project in the apps.

**The person's actions on the board**
- Start on a "New from Basecamp/Jira" item is `start_task`.
- **Send back** is `reply_to_task` with `send_back: true`. The hub checks that the task is
  checking (`bad_request` otherwise). The reply goes to the agent as "Sent back from checking:
  <why>", and once the agent took it the task is active again. A hub from before P43.5 carries
  the reply and leaves the task checking.
- Answer is `reply_to_task`. Review and Merge open the task's page and its PR in the apps.

## Decided in P43.6

The Linux app's board (#1605) settles what the v3 mockup left to the apps:

- **No New task in the apps.** A client's `put_ledger_entry` for the person's own ledger is
  accepted on the wire, but "The agent owns its tasks" (A task) still holds: the person tells
  the agent, and P43.5's actions on the board don't include making a task. The mockup's New
  task sheet is left out until the owner decides otherwise.
- **The area picker** on a task's page is the one change the person makes to a native task: it
  reads the task afresh (`list_ledger`) and puts it back unchanged but for `area`, with
  `checks: true`. The hub keeps what checkers found, as for any put.
- **Lanes:** with one project, Lanes is on at first (one lane per area that is not archived, in
  the project's order, then "No area" when any task has none); with All projects it is off at
  first, and on gives one lane per project by name, "No project" last. The choice is
  remembered per project while the app runs.
- **A native task's project** is its area's project, else its first session's project, else
  "No project". A tracker item's is its own.
- **Done today** counts from local midnight; "Show N more · All done" shows the earlier ones.
- **Needs you wording:** "Asks: <question>" (Answer), "Needs your call: <criterion>" (Review),
  "Checks failed twice · <evidence or criterion>" (Review, the only red glyph), "Checks passed
  N of N · ready to merge" (Merge: the page and its PR), "Stalled: the agent stopped coming
  back to it" (Review).
- **Timeline** shows what the record holds: when the task was made, answered, completed in its
  tracker and last changed. A fuller timeline needs the hub to keep a task's history.

## Decided in P43.7

The web app's board (`crates/herder-web`, `tasks_view.rs`) follows "Decided in P43.6" above:
no New task, the area picker, lanes, a native task's project, Done today, the Needs you
wording and the Timeline are the same. One addition: a tracker item whose tracker project feeds
no herder project asks on its page which project to run it in before Start.

## Decided in P43.8

A card that changes stage or lane moves there, in about 0.35 s, easing out with no overshoot,
glow, tint or landing highlight; only a card moving between places animates, never a refresh
or a change of project, area, search, lanes or the Done fold, and the open task's page stays as
it is. Mac and iPhone slide it (#1677). The web app glides it with a transform from where it
was (FLIP, keyed by the task), and the cards around it follow; reduced motion moves it without
animating. The Linux app keeps each card's widget across redraws, so a moved card is the same
widget in its new place: it slides open there while the gap it left closes, as a GTK 4 board
of separate column boxes cannot cheaply glide a widget from one box to another; with
animations off it shows at once.

## Decided in P43.9

Decided 2026-12-30 by the owner. The board shows a person's **Assigned to me** Basecamp to-dos
only from Basecamp projects linked to a herder project: a `TrackerTask` from Basecamp with
section `assigned_to_me` and no `project_id` is left off the board, whatever its state (new,
queued, running, failed), along with its place in the column counts, Needs you and the
sidebar's count. **Show to-dos from unlinked Basecamp projects** in the board's View menu shows
them again; it is off at first and kept per device (the web app in the browser's storage, the
Linux app in `herder-gtk/tasks.ini`, Mac and iPhone in their own settings), so neither the
protocol nor the hub changes, and the hub still lists them. Jira's **Assigned to me** issues
are not filtered: the owner asked for Basecamp only. A to-do a native task completes shows as
that task, as before.

## Work items

| Item | Scope |
| --- | --- |
| [P43.1 · [CONTRACT] Tasks in the ledger](https://github.com/herder-sh/herder/issues/1380) | `LedgerEntrySpec` gains `sessions`, `from`, `refs` (tracker item or URL, completes or related), typed `evidence`, `blocked_on` (session, question with its session, PR or text), `kind` (work, question), `answer`, the `tasks` mark and status `open` (on the wire `active` plus `open: true`). `TrackerTask` gains `entry_id`. `LedgerEntry` gains `stalled`, per-ref write-back state (pending, made, failed), `answered_at` and `seen_at`. Commands `mark_task_seen` and `reply_to_task`. Cap 2000. All compatible with older peers. Hub store migration and the write-back record. |
| [P43.2 · The hub keeps the agent on its tasks](https://github.com/herder-sh/herder/issues/1381) | The uncovered-message note, the stalled-task notes with backoff (idle only when no session runs), the blocked wake-up including PR state changes, the rule to list a message's tasks back to the person, both notes hidden as agent notes, the done check, keeping new fields from older puts, question tasks and their answers, `reply_to_task` forwarding, refusing secret-looking answers, its own note-state table, `start_task`'s choice between a native task and a hand run, and the agent's rules and `ledger` tool text. |
| [P43.3 · Redesigned Tasks screen: one list with filters](https://github.com/herder-sh/herder/issues/1382) | The approved kanban board (v3 mockup, Decided in P43.5): Needs you, To do, Working, Checking and Done, lanes by area for one project and by project for All projects, on P43.5's contract. Before it, an audit and an approved mockup, then a redesigned Tasks screen with filters, on Mac, iPhone and Linux: native tasks and tracker items no task completes, Start (a native task with a personal agent, else P42.6's hand run), read-only for the person; question tasks with unread answers and the Answers filter, replying from Needs you, and the Questions button in the agent's chat header, with their `docs/screens.toml` entries. |
| [P43.4 · Write-back to trackers and task pushes](https://github.com/herder-sh/herder/issues/1395) | Completing and commenting on **completes** refs on verified done, once, through the person's connection; the stall and blocked-on-you pushes. |
| [P43.5 · [CONTRACT] Stages, acceptance criteria and project areas](https://github.com/herder-sh/herder/issues/1599) | Status `checking` (on the wire `active` plus `checking: true`), acceptance `criteria` that only a separate checker session records (`record_task_check`, the `check` tool), `done` needing them all passed, `check_failures` and `checked_by`, and Send back as `reply_to_task` with `send_back`. Project areas (`list_project_areas`, `change_project_area`, a store migration), a task's `area`, and tracker items routed by Basecamp list or Jira component or label (`TrackerTask.area_id`). `herder-client-core`'s `task_stage`, `check_count` and `needs_you`, through the FFI. |
| [P43.6 · Tasks board on Linux](https://github.com/herder-sh/herder/issues/1605) | The board in the Linux app on P43.5's contract: the five columns, lanes by area and by project, the area bar and filter, the task page with Send back and the area picker, the areas sheet with each area's page (owners edit), and the empty, loading, error and offline states. |
| [P43.7 · Tasks board on the web](https://github.com/herder-sh/herder/issues/1606) | The same board, task page and areas in the web app. |
| [P43.8 · Animate a card moving between board columns](https://github.com/herder-sh/herder/issues/1653) | A card changing stage or lane moves there on Mac, iPhone, the web and Linux; refreshes and view changes don't animate; reduced motion crossfades or doesn't animate. |
| [P43.9 · Board shows only to-dos from linked Basecamp projects](https://github.com/herder-sh/herder/issues/1694) | Assigned to me Basecamp to-dos of Basecamp projects that feed no herder project leave the board, its counts and the sidebar's count, unless the View menu's "Show to-dos from unlinked Basecamp projects" is on (off at first, per device), on the web, Linux, Mac and iPhone. |
