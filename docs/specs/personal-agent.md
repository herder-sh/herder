# P39 · Personal agent

Each person gets one chat, their **personal agent**, that runs all their work in herder.
Today a person talks to every session on its own and must remember which one does what.
With a personal agent they say what they want in one place. The agent finds the session the
message is about or starts a new one, follows the work to the end, and reports back. The
person can still open any session and talk to it directly.

Prior art: OpenClaw and Hermes Agent both run one long-lived front-door agent that keeps its
memory in files, compacts its own context, and hands real work to other sessions through
tools. Their lesson, kept here: the front door holds **pointers and summaries, not the work
itself**.

## Decisions

### One per person, per hub

- Every person on a hub, owner or member, has one personal agent. It acts with that
  person's role: an owner's agent can do anything the owner can, and a member's agent never
  gets a shell or a terminal, as the member doesn't.
- One personal agent is reachable from every surface: on a line at the foot of every page of
  the apps (P39.20), pinned at the top of the TUI's session list, and in Slack and Telegram (below). Each
  surface shows the same conversation.
- Each person names their own agent. The hub sets the default name, and only owners change
  it. The name is shown everywhere and given to the agent in its prompt. A future voice
  panel will use it as the wake word, so a shared panel wakes the right person's agent by
  name. The voice panel is not part of this phase.
- Each hub has an **agent prompt** that every personal agent on it gets, edited by owners in
  the hub's settings. It is the only thing personal agents share.

### It runs the work end to end

- It works on its own nearly all the time. When a session it runs asks a question or an
  approval, the agent answers it. It asks its person only about **what** they get: scope,
  product behaviour, UX trade-offs. **How** the work is done is its own decision: the
  approach, retries, merging, deploying.
- It has every power its person has: every session on every machine, secrets through the
  hub's secret tools (it never sees a value), commands, merges and deploys. Provider login
  tokens stay out of reach, as everywhere in herder.
- It never edits code itself, so file contents and build output stay out of its context.
- **Big work gets its own visible session**: a top-level session that can run its own
  children, which the agent watches. Big means it touches more than one crate or app, needs
  design choices, likely needs more than one PR, or will take more than about 30 minutes.
  The person can always say "make this its own session".
- **Small work runs in a hidden helper**: the agent's own child. It does not show in the
  session list. In the agent's chat it shows as a card that opens. The person can
  **promote** a helper into a visible session.
- It creates scheduled jobs whenever the person asks or the work needs them, with the
  `schedule` tool. Their runs report to the agent, not to the person.
- It messages the person on its own only when work finishes (merged, deployed), is blocked,
  or needs their decision. Everything else goes into the ledger quietly.

### It knows every session

- It sees every session on every machine of the hub, including ones it did not start. A
  session joins its ledger when the person mentions it or the agent acts on it.
- Every session keeps a short **summary** of what it is about, written by the same small
  model that writes titles, refreshed when the session goes idle. The agent finds "the
  padding thing" by summaries and titles.
- The agent works with the top of each tree: it messages a session's parent, never a child
  that another session runs, so no session gets orders from two bosses.
- When the person talks to a watched session directly, the agent gets a short note and
  updates the ledger.

### Ledger and memory, not a long transcript

- The **ledger** has one entry per piece of work: goal, session, status, decisions, PRs and
  open questions. It is the agent's working state.
- **Personal memory** holds what the agent learns about its person: preferences, how they
  like things done. The agent writes memory on its own and says so in one line ("noted:
  …"), so the person can catch a wrong one. The person can say "remember …" and "forget …".
- Decisions about a product belong in the repo (specs and issues), written by the session
  doing the work, as AGENTS.md already asks. The agent does not keep a copy.
- The ledger, memory, name and agent prompt live **on the hub**, so the agent can move
  between machines.
- The agent's own conversation is an ordinary session, and its CLI compacts it as any
  session's does. herder adds no rotation and no rebuilt context: what matters is in the
  ledger and memory, which the agent reads through tools, so compaction loses only small
  talk, still searchable in the journal. Revisit only if it drifts in practice.

### It runs on the best machine

- The hub places the agent, as it places a scheduled run: a connected machine marked 24/7,
  has an account with room for the provider, then the fewest running sessions. If
  that machine goes away, the hub places it again and the agent carries on from its ledger.
- That placement becomes the hub's own, used by scheduled runs, `spawn` with `needs`, the
  personal agent, and a new **Best machine** choice when anyone creates a session.
- Placement needs, in order: the machine is online and in the work's set of machines (P39.13),
  meets `needs`, **has
  the project cloned**, and has a usable account of the provider; then the most account
  headroom; then the lowest load. When nothing fits, the work waits and the agent tells its
  person why ("waiting: no online machine has herder cloned"). Cloning a project onto a
  machine on its own is later work.

### Chat surfaces

- Every message to a Slack or Telegram bot goes to the sender's personal agent, which
  answers in that thread and posts updates there for work started from it. A bot no longer
  starts a session for each new thread. The agent decides when a new session is needed.
- Each sender reaches their own agent with their own role. Nobody acts with someone else's
  agent, and a sender who is not a person on the hub reaches none.

### Defaults set while writing the spec

The owner has not reviewed these yet. Change them here before they are built:

- The concept is called **personal agent** in code and docs; people see it by its name.
  The default name on a new hub is **Collie**. It is a weak wake word (it sounds like
  "Kelly" and "holy"), which the voice panel will have to deal with.
- No memory shared across people at first. The agent prompt and the repo play that role.
- A visible session the agent starts is owned by its person, as if they had started it.

### Decided in P39.1

- A client asks its hub with `place_session` and a `PlacementSpec`: project, provider, optional
  model, permission mode, `needs` and first prompt. An agent asks through its host with the same
  command carried as a schedule command (`ScheduleCommandBody::PlaceSession`), as the person who
  prompted it. `list_placements` and `cancel_placement` go with it, and the hub sends every
  request to clients as `placements` whenever one changes.
- The hub answers at once with the `Placement`: `starting` on the host picked, or `waiting` with a
  `WaitReason` and a message for the person, such as "no online machine has herder cloned". It
  follows it to `placed`, with the host and session. A waiting request is tried again every second
  and whenever a host changes, until it is placed or cancelled.
- One placement (`hub::schedules::place`) serves scheduled runs, `needs` children and placed
  sessions. Placed sessions add one rule before the others: the machine has the person on it, as
  an owner or a member. Hosts now report their members in `HostFacts.members` for that. Wait
  reasons follow the rule order: `no_machine`, `needs`, `not_cloned`, `no_account`,
  `no_room`, and `refused` when only machines that turned it down fit.
- The hub sends the chosen host `start_placed_session`. The host creates the session as the
  person, in the permission mode asked (else the project's default), capped by
  `[hub_work] max_permission`, sends the prompt, and answers `placed_session_started`. A host that
  refuses or does not answer within ten seconds is passed over for that request for a minute. A
  host that is sent one again answers with the same session, not a second one.
- Requests live in the hub's memory only: a hub restart drops those still waiting. Placed ones
  stay listed for ten minutes.
- Placement needed the Scheduled jobs integration on, and used its ticked machines, with an
  `off` wait reason. P39.13 replaced that: Best machine needs no integration, and prefers the
  person's 24/7 machines.

### Decided in P39.2

- `herder-client-core` keeps a hub's `placements` as a live value, `Machine.placements` (also in
  the FFI's `Machine`): everyone's requests, replaced by each list the hub sends, empty while not
  connected. This adds a field to its public API.
- **Best machine** is the first choice of the machine picker of a project's new session, while a
  hub is connected (the first, with several). Since P39.14 it is also the default. A chat or a repository by path has none: placement
  needs a project. On the Mac, iPhone and Linux it is in the draft's machine menu, and the
  account then reads "Any Claude account": the machine picked starts it on one of its own. In the
  TUI it is the first row of the project's machines; its form has no path, and its account cycles
  the providers of every machine's accounts.
- The apps send the draft's first prompt with the request, on Mac and iPhone with its images and
  files since P39.18, to a hub newer than 0.32.0: an older one would drop them, so the draft says
  to update it. The Linux draft takes no attachments, and the web app's has no Best machine. The
  TUI sends no prompt, as its new session has none.
- Mac and iPhone keep what was sent on the device until the session is placed. A refusal, a
  cancel, a hub that no longer has the request, or an app that quit before the hub answered puts
  it back in the draft, before whatever was written there since.
- The draft then says where the request stands from the hub's `placements`: "Finding the best
  machine…", "Waiting: <the hub's message>" with Cancel, or "Starting a session on <machine>…".
  Once placed it opens the session: on its machine when the device is paired with it, else
  through the hub. A refusal puts the prompt back and shows the hub's message.
- Leaving a draft leaves its request to the hub: it is still placed, and the session shows in
  the list. Opening the project's draft again shows your own request still waiting or starting,
  with Cancel. On Mac and iPhone, where a project can have several drafts (#1547), each request
  has a row of its own in the lists until its session is there, one sent from another of your
  devices too. The row opens it, with Cancel, and new drafts start empty. In the TUI, Esc on a
  waiting request cancels it.

### Decided in P39.3

- A summary is journaled as a `summary_changed` event (`summary`, no `by`), projected to the
  session row and carried as `summary` on `SessionHead` and on the hub's `SessionSummary`.
  It is at most `MAX_SUMMARY_CHARS` (400) characters, one line (`clean_summary`).
- The summary job is the title job with its own instruction: same `[titles]` config, CLI,
  model and account; titles off means no summaries either.
- It runs each time a turn ends with no prompt queued (the session goes idle, or waits for
  background agents), so the first summary follows the first turn. One run per session at a
  time; turns that end during one ask for a single further run. An unchanged summary is not
  journaled again.
- Showing it under the title in the session list is left for P39.7; P39.3 is the contract and
  the daemon.

### Decided in P39.4

- A host carries both over its replication connection for the person who prompted the
  agent's session (`acts_for`), as it carries schedule commands (P36.8):
  `list_hub_sessions`, answered with `hub_sessions`, and `session_message`, answered with
  `session_message_result` (`herder_protocol::hub_sessions`). The hub takes them only from a
  host one of its owners owns, for a person on the hub; a person a machine knows only as a
  per-daemon user, not by passkey, is refused before anything reaches the hub.
- `overview` keeps this host's `sessions` and adds `machines`: every other machine that
  replicates to the hub, whether it is online, and its sessions as the hub's index summarizes
  them (title, project, status, branch, PRs, parent, task, summary). Archived sessions and the
  summaries of idle ones are left out, here and on the other machines, unless the call asks for
  them with `archived`: with 1,300 sessions the list was too long for a CLI to read (#1546). A
  person on the hub sees every machine's sessions, as in their own app. With
  the hub out of reach or the person refused, `machines_unavailable` says why and the call
  still succeeds. Without a hub neither field is present.
- `send_session` to a session this host does not have goes through the hub when the host
  has one. The sending host works out the message (sender, `message_id`, hop count,
  permission ceiling) from the sender's journal as for a local one; the hub forwards it, under
  an id of its own, to the host that has the session now; that host delivers it for the
  person with their role there, refusing a person it does not know, and then applies the same
  dedupe, permission check and hop limit as for a local message. A member reaches only
  machines they are on.
- The hub refuses a message itself: `not_found` when no other machine has the session,
  `host_busy` (60 s) when its machine is offline, `not_allowed` when its machine is not an
  owner's. The sender waits up to 60 seconds for the result, `overview` up to 10 for the
  index; a retry with the same `message_id` delivers once.

### Decided in P39.5

- The state lives in the hub's own database (`db/hub.db`, `herder-daemon`'s `hub::store`), as
  scheduled jobs do: tables `personal_agent_defaults` (one row; none means the defaults),
  `personal_agent_names`, `ledger_entries` and `personal_facts`. Every per-person row carries
  its person id, and every read and write is keyed by it: an entry or fact id of another
  person's is answered `not_found`, as one that never existed.
- Client commands, on a hub only (a host answers `unsupported`): `get_personal_agent`,
  `set_personal_agent_name` (no name returns to the hub's default),
  `set_personal_agent_defaults { default_name, prompt }` (owners only), `list_ledger`,
  `put_ledger_entry { entry_id?, entry }` (no id adds an entry; an id replaces every field of
  it, as `edit_schedule` does), `delete_ledger_entry`, `get_personal_memory`,
  `set_personal_fact { fact_id?, text }` and `delete_personal_fact`. They answer
  `personal_agent` (`PersonalAgent { name, named, default_name, prompt }`), `ledger`,
  `ledger_entry`, `personal_memory` and `applied`. Each acts on the sender's own state; no
  command names a person. Members read the agent prompt too: their agent gets it anyway.
- A ledger entry (`LedgerEntry`) is an id, a one-line goal, an optional session (`session_id`
  and `host_id`), a status (`active`, `blocked`, `done`, `dropped`), decisions, PR URLs and
  open questions as lists of text, and when it was created and last changed. The ledger lists
  most recently changed first. P43.1 grows it into the agent's tasks, with more sessions, a status
  `open`, more fields and a cap of 2000 entries ([agent-todos.md](agent-todos.md), Decided
  in P43.1).
- A fact (`PersonalFact`) is an id, one line of text and when it was learned. Personal memory
  is a type and table of its own, not the bot memory's `BotFact`: it has no chat thread, place
  or teller. Facts that look like secrets are refused, as bot facts are.
- Caps: names 40 characters (`MAX_AGENT_NAME_CHARS`), the agent prompt 16 KiB, 100 facts of
  300 characters each, 500 ledger entries of 16 KiB of text each. The agent deletes old entries
  to make room; nothing is pruned on its own.
- The host-to-hub path is P36.8's: the host carries `personal_agent_command` for a person
  (`acts_for`) over its replication connection, answered with `personal_agent_command_result`.
  It carries every personal agent command but `set_personal_agent_defaults`, which owners set
  themselves. The hub takes it only from a host whose latest facts name an owner of the hub,
  authorizes it by the person's role as for their own client, and applies it to that person's
  state.
- No pushed event yet: clients read with the commands when they show the state (P39.7), and
  the agent reads through its tools (P39.6). A push to a person's own clients needs the hub
  to tell clients apart by person, and comes when an app needs the state live.
- A revoked person's state stays in the store, reachable by nobody.

### Decided in P39.6a

- A personal agent is a chat session marked as its person's: `session_created` carries
  `personal_agent` (the person), projected to the store's `sessions.personal_agent` and carried
  as `personal_agent` on `SessionHead` and the hub's `SessionSummary`. Its children are its
  hidden helpers; the apps leave them out of the session list.
- The hub starts one with `start_personal_agent` (`PersonalAgentStart { placement_id,
  person_id, prompt }`) to the host it picked; the host answers with P39.1's
  `placed_session_started`.
- `PersonalAgent` gains `session` (the machine and session it runs in now) and `waiting` (why
  none runs), so the apps can pin it.
- `promote_session { session_id }` makes a helper a visible top-level session: the helper
  journals `session_promoted { from_parent }`, `by` the user who promoted it, its projection
  drops its parent, and it acts for that user from then on. Only a child, on the same machine,
  of a personal agent's session is promoted; one with a request waiting for its agent is
  refused until the agent answers it.
- No hub store change: the sessions an agent watches are its ledger's, and scheduled runs
  report to the agent of the person who created the job (P39.6).

### Decided in P39.6

- **Who runs it.** The hub's `hub::personal_agents` gives every person on the hub one agent
  while the Personal agent integration is on (P39.13), and checks every second. It places the
  agent the way it places any session, with no project: a machine marked 24/7 that is online,
  is owned by one of the hub's owners, has the person on it and has an
  account with room. When nothing fits, the person's `PersonalAgent.waiting` says why. A host
  that refuses, or does not answer within the offer timeout, is skipped for a minute. The hub
  takes the newest live marked session in its index as the person's current agent, so it finds
  the agent again after a restart.
- **The session.** It is a chat on the hub's default account choice for the machine. Its CLI
  runs read-only: no shell, no edits. Its herder tools act with its person's authority, capped
  by the machine's `[hub_work] max_permission`. That cap applies to the permission ceiling of
  its messages, its helpers' modes and the sessions it starts. Its `command` runs as its
  person through the daemon's own agent control. That control never opens a terminal for any
  agent, and a member is refused one by role anyway.
- **What it is told.** The MCP `initialize` instructions add the agent's rules, its name and
  the hub's agent prompt. Its first prompt, written by the hub and sent as the person, holds
  its name, the agent prompt, its ledger and memory, and, after a move, its last conversation:
  the old session's items as the handoff condenses them (`handoff::transcript`, 8,000 tokens),
  as `person:`, `you:` and `note:` lines. A brand-new agent replies with one line. A moved
  agent carries on without saying anything.
- **Moving.** An agent whose machine stays disconnected for 5 minutes is placed again and
  seeded from the old session. One its person archived is replaced at once, without the old
  conversation. `Server::personal_agent_grace` shortens the 5 minutes for tests.
- **Its tools** (`Tool::AGENT`, served only to a session marked as an agent):
  - `ledger` and `memory` carry P39.5's commands through the host.
  - `search_history` searches this person's agent sessions on the agent's own machine,
    newest first.
  - `start_session` starts a visible session as the person, on this machine when it has the
    project, else through `place_session` (which then needs a `provider`, and waits up to a
    minute for the session). It then adds an active ledger entry.
  - `promote` runs `promote_session` as the person and adds a ledger entry.
  - `spawn` from an agent needs the helper's `project_id`. The helper is a non-chat child on a
    new worktree of this machine's clone. A helper whose `needs` this machine lacks is refused
    with a pointer to `start_session`.
- **Parent, not child.** `send_session` from an agent is refused for a session on its own
  machine that is another session's child, and names the parent. The hub checks a child on
  another machine (P39.9).
- **Notes.** The hub reads each batch as it replicates. A session is watched when an active or
  blocked ledger entry names it, or when it is the agent's helper. The agent gets an agent
  message from that session when:
  - a turn finishes, with its final message and PRs;
  - a turn fails;
  - it asks a question or an approval, with the ids;
  - the person writes to it directly. A session's first prompt is not counted, since that
    opens the work.

  Each note goes to the agent's machine as a hub-originated `session_message`, keyed
  `herder-note:<session>:<seq>` so a resent batch delivers nothing twice. While that machine is
  away the note waits on the hub (P39.10). The agent answers a watched session's question with
  `command answer_question` (on another machine through the hub since P39.9), or with `answer`
  for a helper's routed question.
- **Scheduled runs.** When a host reports a run done or failed, the agent of the person who
  created the job gets a note, keyed `herder-run:<run>`. Missed runs are not reported.

### Decided in P39.7

- No client-core change: `Machine.person_id`, `SessionHead.personal_agent` and
  `SessionHead.summary` already carry what the apps need, and each app sends the personal
  agent commands to its hub itself.
- The agent's session is the newest live session any connected machine lists with
  `personal_agent` equal to that machine's `person_id` (the TUI also takes
  `PersonalAgent.session` when no listing is marked). Only a connected hub that knows the
  device as a person gives an agent. Its subtree (the agent and every helper below it) is left
  out of every list; the agent is pinned instead.
- Where it is pinned (in the apps, superseded by P39.20's line; the TUI keeps its row): at the top of the Board (Sessions) and the chats on the Mac, iPhone and
  Linux, and at the top of the TUI's session tree. The row is the agent's name over its
  summary; while no agent runs it says `Waiting: <the hub's reason>` and does not open.
- The apps ask `get_personal_agent` when the hub connects, whenever the listed agent session
  appears, goes or changes, when the hub's Personal agent settings open, and after each save
  (whose answer is the agent). No polling: a changing wait reason shows once the agent
  session changes or the settings open.
- In the agent's transcript each `child_spawned` is a helper card: title, state and summary,
  **Open** and **Promote**, which sends `promote_session` to the helper's machine. A promoted
  helper loses its parent (`session_promoted`) and so shows in the lists. The TUI numbers its
  cards: `/helper <n>` opens one, `/promote [n]` promotes it, or the open helper.
- Settings live on the hub's page (Overview), under **Personal agent**: "Your agent's name",
  blank for the hub's default (`set_personal_agent_name` with no name). Owners also see
  **Every agent on this hub**: the default name and the agent prompt, saved together with
  `set_personal_agent_defaults`; P39.14 moved these to the Personal agent integration's page. Members do not see the defaults. The TUI does it with
  `/agent` (says the name), `/agent name [<name>]`, and for owners `/agent default <name>`
  and `/agent prompt <text>`.
- The summary shows on one line under the title of every session row on the Mac, iPhone and
  Linux, and under each top-level session of the TUI's tree, where a second line is all the
  sidebar has room for.

### Decided in P39.8

- **Who reaches which agent.** On a host linked to a hub, every direct message and every
  mention to a Slack or Telegram bot, from someone its allowlist lets drive there (`dm`,
  `channels`), goes to the sender's own agent: the person is the allowlist entry's linked
  herder user, as the host knows them by passkey on the hub. It always goes through the hub
  (`agent_prompt`, `herder_protocol::bot_agents`), even when the agent runs on the bot's own
  machine. The agent's machine sends it as a prompt from the person, with their role there, so
  the app shows it as theirs. Its text carries what the thread said before it, and its files, as
  a session's prompt did.
- **When no agent takes it.** A sender linked to no person on the hub gets a note only they see,
  saying an owner links them under Bots. A person not on the hub, the personal agent off, an agent waiting
  for a machine or still starting, and an agent's machine that is away are refused by the hub,
  and the bot posts the reason in the thread.
- **Answers.** The hub follows the agent's journal as it replicates. The turn a forwarded prompt
  starts, found by its prompt id (P39.10), answers in that thread (`agent_post`, `reply`): its
  final message, "Stopped.", or the error it stopped on. The bot shows the thread working until then. In a
  channel each post starts "For ‹name›:", so two people's agents in one channel are told apart;
  in a direct message it does not.
- **What the agent says on its own.** A turn a note starts posts its final message in the
  thread the work was started from: the thread whose prompt's turn was running when the agent
  put the work's session in its ledger (`start_session` does) or spawned it as a helper.
  Anything else, such as a scheduled run's report, goes to the thread its person wrote in last;
  before they wrote in any, nowhere. The agent answers a note its person need not hear of with
  only `(quiet)`, which posts nothing; its rules say so. The hub keeps these threads across its
  restarts (P39.10).
- **No session per thread.** With a hub, the bot starts and links no session, posts no
  session's events (old linked threads go quiet), sends no `notify` messages, and has no
  commands: `sessions`, `continue`, `use`, `status` and `help` are sent to the agent like any
  message, which finds sessions and picks projects itself. A bot's defaults and channel bindings
  are unused there.
- **Without a hub** there is no personal agent, so a bot works as before: a thread is a session,
  with its commands.
- Known limits, left for later: a hub link removed while the daemon runs takes effect for bots
  at its restart. P39.11 lifted the other two.

### Decided in P39.11

- **Questions.** A question the agent asks its person (`question_asked` in its own session) goes
  to the thread its turn answers in: the prompt's thread for a turn a chat started, posted as
  its answer (so the thread stops showing "working…"), or for a turn a note started the thread
  the note's work reports to, as something it says on its own. A turn started in the app asks
  in no chat. The post is the question, its choices as a list, and "Reply here to answer."
- **Answers.** While it is open (until it is answered, or its turn ends), the next message from
  that thread is the answer: the hub forwards it with the question's `question_id`, and the
  agent's machine answers the question with it as text, with its files, as the person with
  their role there (`answer_question`). A message from any other thread is a prompt, as
  before. A question answered meanwhile, such as in the app, makes the message a prompt. The
  result says `answered`; the hub then stops waiting for that prompt's turn, and the running
  turn answers in the thread the answer came from.
- **Stop.** The chat's own Stop (Slack's, on an agent thread) and the Stop button the bot puts on
  its "working…" message (Telegram's, and Slack's where it shows no agent status) send
  `agent_stop` for the presser, through the hub as a prompt goes, and the agent's machine
  interrupts the agent's running turn as the person. It stops the presser's own agent, whatever
  thread its turn came from: nobody stops someone else's. The thread stops showing work at
  once; the turn's thread gets "Stopped." as before. With nothing running, the presser alone is
  told "Your personal agent is not working on anything."
- **The bot page.** On a machine linked to a hub (as `get_hub_link` says), the Mac, iPhone and
  Linux bot page shows **Messages**, "Each person talks to their own personal agent", saying
  which hub, how to answer and stop, and that a person not linked to a herder user reaches no
  agent, in place of New threads and Channels, which such a bot does not use. Without a hub the
  page is as before, `use ‹project›` included, as such a bot still takes it. The person sheet's
  switch hints still describe a bot without a hub; left for later.

### Decided in P39.9

- **Answers across machines.** An agent's `command` `answer_question` or `answer_approval` for a
  session its machine does not have goes through the hub when the machine has one, as a
  `session_answer` (P39.9a) for the person the agent acts for. The hub routes it like P39.4's
  `session_message`: it takes it only from an owner's host for a person on the hub, forwards it
  under an id of its own to the host that has the session now, and refuses it itself with
  `not_found`, `host_busy` (60 s) or `not_allowed`. That host answers it as the person, with
  their role there, as their app would; the session journals the answer `by` them. The sender
  waits up to 60 seconds. This works for any agent with `command`, as `send_session` across
  machines does, not only personal agents.
- An answer to another machine's session carries no images or files, and is refused if it
  has any: answer in text. As on one machine, an answer to a question that is no longer open
  is `applied` and changes nothing.
- **Parent, not child, across machines.** The hub refuses a `session_message` from a
  personal agent's session to a session its index lists as another session's child, with
  `not_allowed`, and names the parent. It reads both from its index: the sender's
  `personal_agent` and the target's `parent`. This needs no contract change. A child the
  index does not list yet is not found anyway.

### Decided in P39.10

- **Notes wait for the agent.** The hub keeps every note in its database (`agent_notes`, once per
  person and message id, 200 per person at most: the oldest make room) until the agent's
  machine answers that it took it, or refuses it as `not_allowed`. A note raised while the
  agent's machine is away, or while the agent is being placed again, is sent when the hub next
  sees the agent run on a connected machine: when the hub starts, when the machine comes back,
  and when the agent starts on another one. Sent again, a note the agent's session took before
  is taken once, by its key. A note for a person with no agent waits the same way.
- **Threads survive a hub restart.** The thread each piece of work was started from
  (`agent_work_threads`; the first one stays) and the thread each person wrote in last
  (`agent_last_threads`) are kept in the hub's database and read back when it starts. Prompts
  forwarded and not answered yet, and which thread's turn runs now, are still in memory only: a
  prompt whose turn starts across a hub restart is answered in the app only.
- **A prompt's turn is found by id.** The hub forwards a bot's prompt with a `prompt_id` of its
  own; the agent's machine queues it under that id, and a prompt's `user_message` item carries
  its queued prompt's id (every prompt's, not only these). The hub finds the turn by that id,
  so the same text typed in the app is never answered in the thread.

### Decided in P39.13

The default that machines running a personal agent or a Best-machine session are those ticked
in the Scheduled jobs integration, which must be on, was never the owner's, and is gone: the
personal agent is a separate feature.

- **The personal agent is its own integration, off by default.** Its enabled flag is in the
  hub's store (`personal_agent_integration`; a row while on). Owners turn it on with
  `set_personal_agent_enabled { enabled }`, answered with `personal_agent`; everyone reads it
  as `PersonalAgent.enabled`. While off, no agent is placed, `waiting` is "the personal agent
  is off on this hub: an owner turns it on in the herder app, under Integrations", and the hub
  refuses bot messages to an agent with that reason. An agent already running when it is
  turned off is left as it is.
- **Where it runs.** While on, an agent runs on a connected machine marked 24/7 (the machine's
  own `[hub_work] always_on`, set on its page; `scheduled-jobs.md`, P39.13) that one of the
  hub's owners owns and the person is on, ranked by the shared placement: account headroom,
  then load. With none marked, its `waiting` says "no machine marked 24/7 that has you on it
  is online: an owner marks one 24/7 on its page in the herder app".
- **Best machine and `start_session`** need no integration: they place on the connected
  machines marked 24/7 that the asking person is an owner or member of; while none of those
  is marked, on every connected machine the person is on. Either way the machine must have
  the project and a usable account (and meet `needs`), ranked the same way, so a 24/7 machine
  is taken over an unmarked one with more room, and a marked one without the project makes
  the request wait rather than fall back. `WaitReason::Off` is gone; with no machine the
  reason is `no_machine`, "no machine that has you on it is online".
- **Scheduled jobs** uses the same 24/7 mark instead of machines ticked in it; its switch
  stays, and `spawn` with `needs` follows it as before.
- The 24/7 switch on the machine page and the Personal agent integration in the apps are
  P39.14.

### Decided in P39.14

- **24/7 on a machine's page.** Hub work, on a machine's page in the Mac, iPhone and Linux apps,
  has a **24/7** switch above the permission cap, saved with `set_hub_work` and keeping the cap,
  as the cap keeps the mark. "On around the clock: runs scheduled jobs and personal agents". The
  section shows only to the machine's owners, as before: `get_hub_work` answers owners only, so
  a member cannot read the mark, and showing it read-only to members needs a contract change
  (the hub telling clients each machine's mark), left for later. The TUI's machines panel marks
  the selected machine 24/7, or not, with `c`, for owners, and says which it now is.
- **Which machines are 24/7.** No client command lists them. The apps ask `get_hub_work` of each
  machine the hub lists (`hosts`) that the device owns and is connected to, and list those
  marked, each opening its page (`AlwaysOnSection`, `linux/src/always_on.rs`). Machines this
  device does not own go unsaid; with none, the list says only their owners see the mark. The
  same list shows on the Personal agent page and on Scheduled jobs' page while it is on, in
  place of the machine checkboxes P39.13 removed: "Each run goes to one of the hub owners'
  machines marked 24/7 that has the job's project."
- **The Personal agent integration.** Integrations on the Mac, iPhone and Linux has a
  **Personal agent** row after Scheduled jobs, on the hub the person's agent lives on (the first
  connected hub that knows this device as a person, as for the pinned row): "On", "On · waiting"
  while the hub gives a wait reason, "Off" with Set up (owners only), or "Needs a hub". Its page
  has the on/off switch (owners; read-only for members), the hub's wait reason as a warning
  callout, for owners **Every agent on this hub** (default name and agent prompt, moved here
  from the hub's page), and the 24/7 machines. The hub's page keeps only "Your agent's name",
  which every person sets for themselves. In the TUI, which has no Integrations, owners use
  `/agent on` and `/agent off`, and `/agent` says when it is off.
- **Best machine is the default.** A project's new session starts on Best machine whenever a
  hub is connected, on the Mac, iPhone and Linux (the draft) and in the TUI (the cursor starts
  on it), so a person only types the prompt. Picking a machine still works, and the draft keeps
  that choice. The menu says "On your 24/7 machines" under it (the TUI: "your 24/7 machines").
  A chat or a repository by path has none, as before.
- **Copy.** The apps no longer say that Scheduled jobs must be on for Best machine or the
  personal agent.

### Decided in P39.15

The chat reads as a conversation between the person and their agent only.

- **What a turn shows.** `herder-client-core` decides it for every app (`agent_turn_after`,
  `AgentTurn`), from the session's events, so old histories read the same way. A turn only notes
  (or other agents' messages) started is *hidden* while it runs, and once it ends with
  `(quiet)`, the reply that keeps a note out of Slack and Telegram, or with no message.
  Otherwise it is *folded*: the agent's last message, with the note as one line that opens.
  Its tool calls, reasoning and passing messages stay hidden, as in a chat thread.
  A turn whose start has not loaded yet counts as one a note started.
- **Never hidden.** A turn with a message the person wrote, whatever else is in it; a turn that
  failed or was stopped; and, at once, a question, approval request or artifact for the person.
- **The line.** The hub words it as it writes the note (`AgentMessage.note.line`): "PR 1342
  helper finished". A note from before this, or another agent's message, says "Note from
  another session".
- **Show agent activity.** A switch in the chat's menu, off by default, shows everything as any
  session does. Queued notes are listed above the composer only while it is on.
- **No unread mark.** A hidden turn does not mark the session done. The hub's pushes already
  leave out every turn a person's message did not start.
- **Stale notes.** A note about a question or approval request names it
  (`AgentMessage.note.request`). Once it is resolved, by anyone, or its turn ends, the note is
  taken off the hub's kept notes and, with `withdraw_note`, off the agent's queue. A session on
  the agent's own machine is also checked as the note's turn is about to start.

### Decided in P39.17

The agent looks like itself, not like one more session.

- **One name.** Its session is called by the agent's name, from one source: the hub. The hub
  tells the agent's machine the name when the session starts, when someone changes it and when
  the machine comes back (`name_personal_agent`), and the machine titles the session so. The
  automatic titler leaves it alone, and nobody can rename or retitle it: its name is set on the
  hub's page. Before, the pinned row asked the hub for the name while headers, windows, search
  and notifications showed the session's own title, which was written from the conversation. On
  a machine on an older herder the apps use the hub's name themselves.
- **One mark.** A filled round letter in the accent, where a session has an outlined state: in
  the pinned row (since P39.20, the line), and beside the name in its chat's header. The state shows at the mark's
  corner only when the person has something to do; what it does on its own is not news.
- **Its place.** (Superseded by P39.20's line.) Pinned above the sessions of the Board and the chats, in a card of its own,
  also while the hub is away. What it is about stays the row's small second line. The web app,
  which shows no list beside an open session, also has it at the top of its sidebar.
- **Its header.** Tinted with the accent, with "All machines" where a session names its
  machine and branch: the agent works on every one. The machine it runs on is in the
  inspector.

### Decided in P39.18a

- `PlacementSpec` gains `images` and `files`, as `send_prompt` has them, sent with the session's
  first prompt; a request may carry them with no text. This replaces P39.2's text only.
- `HostFacts` gains `placed_attachments` and `image_providers`: whether the host sends what a
  placed session carries, and the providers it can send images to. The hub places a session with
  images or files only on a host that takes them; with none it waits (`needs`), saying to update
  herder on the machines, or that the provider takes no images. So a host older than this is
  never sent one, rather than starting it without them.
- The hub refuses at once what `send_prompt` would refuse for its type or size, and holds at most
  64 MB of images and files, in memory, for requests not placed yet; it refuses more
  (`unavailable`). It drops a request's once it is placed.
- A host has ten seconds to answer, as before, and a second more for each 256 KB it is sent,
  with the requests before it. A session it says it started later still counts, unless another
  host was first: the request goes to no other. Bytes
  of a message still coming count as the hub being heard, so a slow link brings a large one
  without the host hanging up.
- A hub older than this ignores the images and files, so a client sends them only to a newer one.

### Decided in P39.20

A person reaches their agent from every page of herder, and by voice from any Mac app. They
chose this from four mockups; `docs/mockups/agent-line.tsx` is the one, with made-up data
(`herder artifact preview docs/mockups/agent-line.tsx` opens it). Where the mockup and this
section differ, this section holds. "Collie" below stands for the agent's name.

**The line.** One line at the foot of every page says how things stand with the agent, and
opens its chat. It replaces the row pinned above the Board and the chats (P39.7, "Its place" in
P39.17), which goes from the Mac, iPhone, Linux and web apps; the TUI keeps its row. The line
never holds a text field.

- **Wide**: wherever the app shows its sidebar, so also on the iPad and in a wide browser window.
  36 points across the window's foot (44 for touch): the agent's mark (22 points), its name in
  bold, one line of text cut at its end, then the answers when there are any.
- **Narrow**: the iPhone's tabs, and a Linux or browser window narrow enough to fold its sidebar
  away. The mark and the text, with no name and no answer buttons: a tap opens the chat. On the
  iPhone it sits above the tabs. A session has no tabs there, so instead the agent's mark is at
  its top right corner, with the same badge.
- The first of these that holds is what it says:

| State | Text | Looks | Answers in the wide line |
| --- | --- | --- | --- |
| No agent is listed, and no connected hub that knows the person has its Personal agent integration on (`PersonalAgent.enabled`) | No line | | |
| No agent runs | `Waiting: ` and the hub's reason | Amber text | |
| No agent runs, and the hub gives no reason | `Starting…` | Tertiary text | |
| An approval waits | `Needs your approval` | Amber text, amber badge on the mark | `Review`, which opens the chat |
| A question waits | The first line of the question, without Markdown marks | The same | The choices, as buttons, when it is that session’s only request: a single-choice question with two choices of at most 20 characters each; otherwise `Answer`, which opens the chat |
| Its account is signed out | `Needs sign-in` | The same | |
| It needs the person, with no request known here | `Needs you` | The same | |
| It stopped on an error | `Error` | Red text, the error badge | |
| It finished a turn this device has not shown (`(quiet)` and hidden turns do not count, P39.15) | The first line of its last message, without Markdown marks | Primary text | |
| It waits for a usage limit | `Waiting for capacity` | Tertiary text | |
| It works on something the person can see | `Working…` | Tertiary text | |
| None of these | `Following 5 sessions`, `Following 1 session`, or `Ready` for none | Tertiary text | |

- **Which request.** The agent's own first, in the order its chat shows them (an approval before a
  question), then the oldest of its helpers' that reached the person.
- **What it follows** is the sessions on its unfinished tasks (open, active or blocked), each
  once, from the hub's `list_ledger`. The apps ask when an agent is first listed and each time
  its turn ends. Until the hub answers, the line says `Ready`.
- No sound, count or dot goes with news. Opening the chat makes it seen, on this device.
- **Away.** While the hub or the agent's machine is away, a listed agent's line keeps what it last
  said. With no agent listed, only the hub knows why, so the line goes until it is back.
- **The integration off** hides the line, unless an agent that already runs is still listed: its
  requests must stay in reach. It is off by default, and a line on every page about something
  nobody turned on would be in the way.
- The web subscribes to the agent's session whatever page shows, for its requests and last
  message, which a session's listing does not carry.

**The chat.** A click on the line, on the mark, or ⌘J opens the agent's session, and closes it
again, as does Escape. With the agent's session already open in full, they do nothing. On Linux
the key is Ctrl+J, also while a composer has the keyboard. On the web, where a key is a single one
and browsers keep Ctrl's, it is J, outside a text field; Escape closes the chat from inside one.

- Wide, it opens at the window's bottom right, above the line, 356 × 580 points and never taller
  than the window. Its header moves it, and it opens where it was left, always whole in the window.
  (Changed in P39.29 and P39.30: it opened at the left.) Narrow, it is a sheet of nearly the full
  height.
- Its header is the agent's tinted one (P39.17), with **Open in full**, which opens the session
  as before, and **Close**. Under it is the session view: transcript, requests with their
  buttons, and composer.
- Images and files dropped anywhere on the chat go to its composer, and on the Mac and the web so does an image pasted
  while no text has the keyboard (P39.29, P39.30). Its images show as thumbnails, each with a
  remove button. Linux and the web take images only.
- The composer says `Message Collie`, and what any session's says while a question waits or a
  turn runs.
- **Its draft** is one, whichever session the agent runs in and also while none runs, so what is
  typed stays when the agent moves to another machine.
- **The page on screen.** (Changed in P39.29 and P39.30: it used to go with every message unless
  taken off, which nobody had asked for.) A message names no page by itself. The attach
  menu offers the herder page behind the chat, `This page: ` and its name: a session's title, a
  project's name, or the page's title. It offers none on the Board or on Chats, or while a question
  waits. Once added, a removable label above the composer says `About: ` and the name. That one message ends
  with a blank line and `(On screen in herder: <name>)`, so the person sees exactly what was sent,
  and the next names none. A message that starts with `/` never carries it. Closing the chat takes
  it off. The agent is told only this name, and nothing at all of other apps.
- **No agent running.** The chat still opens. It says the line's text, and
  `What you write is kept until Collie runs.` A text box keeps the words on this device and cannot
  send. They are in the agent's composer once one runs; the person sends them.
- **In Integrations**, the Personal agent page says "Each person on the hub gets one chat, their
  personal agent, on the line at the foot of every page. It starts and follows their work in
  herder, and answers them in Slack and Telegram."

**Voice on the Mac.** ⌃⇧⌘ Space from any app, while herder runs, with or without a window. It is
a shortcut like the others: Settings changes or removes it. ⌃⌥⌘D, **Speak to chat**, stays as it
is.

- **Hold** it, talk, and let go to send. **Tap** it (down for less than 350 ms) to start, and tap
  again to send. **Escape** stops: nothing is sent. Escape is taken from the app in front only
  while herder listens, and that app keeps the keyboard throughout.
- The words are sent two seconds after that, unless the person takes them back with **Undo**.
- The line has a microphone at its right end, with `Hold ⌃⇧⌘ Space`, or the key it has now. A
  click on it starts listening, as a tap of the key.
- **The capsule** hangs centred under the menu bar of the screen in use:

| State | What it says | Buttons |
| --- | --- | --- |
| Listening, no words yet | `Say it…`, then `Let go to send · Esc cancels`, or after a tap `Tap ⌃⇧⌘ Space to send · Esc cancels` | |
| Listening | The words so far, a waveform, and the same hint | |
| Listening while the agent's question waits | The question above the words | |
| Writing down the last words, or the speech model still loads | The words so far, `Finishing…` | `Cancel` |
| Sent | `Sent to Collie`, or `Answered Collie`, for two seconds | `Undo` |
| Taken back | `Taken back. Nothing was sent.` | |
| Escape | `Cancelled. Nothing was sent.` | |
| Answer | The first lines of the agent's answer, for eight seconds, longer while the pointer is on it | `Reply`, `Open chat` |
| Nothing heard | `No speech heard. Nothing was sent.` | |
| Microphone refused | `herder can’t use the microphone`, `Allow it once in System Settings, or type to Collie.` | `Open System Settings`, `Type instead` |
| No microphone, or it is in use | Dictation's own words for it | `Type instead` |
| Speech recognition fails | `Speech recognition failed`, and why | `Type instead` |
| No agent runs | `Collie isn’t running. Your words are kept in the chat.` | `Open chat` |
| The send fails | `Not sent. Your words are kept in the chat.` | `Open chat` |
| No hub | `Your agent needs a hub.` | `Open herder` |
| The integration is off, with no agent | `Your agent is off. A hub’s owner turns it on in Integrations.` | `Open herder` |

- **Images** go with the words (P39.29). While herder listens, the capsule takes them pasted with ⌘V,
  dropped on it, or picked with its **+**, and shows each as a thumbnail with a remove button. ⌘V, or
  V while the key is held, is taken from the app in front only while herder listens and an image is on
  the clipboard; the capsule then says `⌘V adds the image you copied`. Picking goes on listening once the
  key is up. They are sent as the chat's composer sends them, with an answer too, and alone when
  nothing was said. What is kept, undone or stopped below is kept, undone or stopped with its images.
  Other files go in the chat. The iPhone's card takes no images: a picker over it would end the
  recording.
- **The microphone opens with the key**, before the speech model has loaded, so the first words
  are heard. The very first press asks for the microphone instead; nothing is recorded until the
  person has answered.
- **The key again**: during the two seconds it sends the first words at once and listens anew;
  while an answer shows it listens; during `Finishing…` it does nothing. While a composer
  dictates, it stops that dictation, whose words stay in that composer, and starts nothing.
  Nor does it start anything while that composer still writes its last words down.
- **A recording that breaks off**, as when headphones come or go, is not sent: its words are kept,
  and the capsule says so.
- **Nobody ends it**, as when the person walks away: after five minutes herder stops listening and
  keeps the words, unsent, as above.
- **Words are never lost.** Unless the person stops them with Escape or Undo, words that cannot
  be sent go to the end of the draft in the agent's chat. With part of the speech written down,
  that part is kept. If herder quits within the two seconds, they are kept too.
- **A spoken answer** settles a question of the agent's own session, when that is its only one
  and the capsule showed it as the person spoke: a choice said by its name picks it, anything
  else is the answer in the person's words. If it is answered meanwhile
  the words go as a message. Speech never answers an approval, or a helper's question: the words
  go to the agent as a message, and the approval stays a button.
- **The page on screen** never goes with speech (P39.29).
- **Speech recognition** follows the dictation settings on this Mac and needs none of them:
  until someone chooses there it is Apple's own, on the device. A Whisper model that is chosen
  but not downloaded does not stop it: it uses Apple's.
- **A taken key.** If the system refuses the key, or another herder shortcut has it, Settings
  says so beside it and the line shows no key; the microphone in the line works.
- **The menu bar mark** is the agent's mark, amber when it needs the person. Its menu has what
  the line says, **Talk to Collie**, **Open chat** and **Open herder**. It can be removed, and put
  back in Settings; the key works without it.
- **Opening at login.** After the first words sent with the key, once the capsule would go, it
  asks once: `Open herder when you log in?`, `The key works only while herder runs.`, with
  **Open at login** and **Not now**. Settings has the same switch.

**Voice on the iPhone.** A microphone at the end of the line, and at the end of the chat's header,
starts listening with a tap. So does a new action, **Talk to your agent**, for the Action button,
the Shortcuts app and Siri ("Talk to my agent in herder"): it opens herder, listening. **Ask
herder** and **Speak to chat** stay as they are.

- It shows as a card over the page, above the tabs: the mark, the words so far, the waveform,
  and the buttons `Cancel` and `Send`. No key is held, so there is no hint line. After `Send`, the
  states, words, two seconds of `Undo`, answers and kept words are the capsule's; `Open System
  Settings` is `Open Settings`, and there is no `Open herder`.
- **Leaving herder** while it listens sends nothing: the words so far go to the draft in the agent's
  chat. Words already sent go at once, without the rest of the two seconds. A sheet over the card
  does the same. Why nothing was sent, or the answer, then waits until the person is back.
- **Locked.** An action that opens herder makes the iPhone ask for Face ID or the passcode first,
  so nothing is recorded or sent before. One control does otherwise: see "Without opening herder".
- The rule that no action of herder's in Shortcuts approves, answers or opens a terminal changes
  in one point: words the person speaks after **Talk to your agent** may answer the agent's
  question, as on the Mac.

**Without opening herder** (P39.26). iOS offers two controls of herder's for Control Centre, the
Lock Screen and the Action button. **Open herder and talk** is the action above. **Talk to your
agent** records where the person is, also on a locked iPhone, and this changes what P39.20 first
decided: its words are sent without Face ID or the passcode.

- **Who can use it.** Whoever holds the iPhone, once its owner has added the control. Nothing adds
  it by itself, and Siri, Spotlight and the Shortcuts app do not offer it.
- **What it can do** is send the person's agent a message, and nothing else. It answers no question
  and no approval, whatever is said: those, the chat and every session need herder open. But as
  any message of the person's, it can set aside a turn of the agent's that runs on (#1552), which
  withdraws what that turn asked: the agent then asks again. The agent can still do whatever its
  person can, so a message is an order.
- **The message says so.** It ends with a blank line and `(Spoken to herder’s control on the
  iPhone, which works while it is locked)`, also when the iPhone was not locked: herder cannot tell
  for sure, as iOS reports a lock some seconds late. The words never carry a page's name.
- **The setting**, "Send without opening herder", is beside the agent's name on the hub's page, also
  while the hub cannot be reached, on this iPhone only, and nothing else turns it on or off. On, which is how it starts
  (`AgentControl.sendsByDefault`), words are sent. Off, they are recorded all the same and wait in
  the agent's chat, for the person to read and send. *Decided:* it starts on, for a control that
  works at once, though whoever holds the locked iPhone can then give the agent orders. *Rejected:*
  starting off, and sending only after Face ID with no setting.
- **It ends** with a second press of the control, or by itself: two seconds after speech, or eight
  with none, counted from when herder hears the microphone. After two minutes it stops and keeps
  the words unsent, as noise never pauses. So it does when a call or another app takes the
  microphone: half a sentence is never sent.
- **On their way**, the words are in the draft of the agent's chat too, as herder can be ended
  without being told, but not while herder is on the screen: the person would send them again.
- **Taking back.** A press of the control in the two seconds takes the words back. Later, while
  they are on their way, it says so and records nothing. The Live
  Activity has `Send` and `Undo` too, but iOS lets no button of one work on a locked iPhone before
  Face ID or the passcode.
- **The Live Activity**, on the Lock Screen and in the Dynamic Island, is there for as long as it
  records: without one iOS stops the recording. It says:

| State | What it says | Button |
| --- | --- | --- |
| Listening | `Listening`, `Say it…` or the words so far, `Ends when you stop talking.` | `Send` |
| Writing down the last words | `Finishing…` | |
| Sent | `Sent to Collie`, `Press the control again to take it back.` | `Undo` |
| After the two seconds | `On its way to Collie`, with `Too late to take it back.` once the control is pressed | |
| The agent's machine has it | `Sent to Collie`, `Its answer will be in the chat.` | |
| iOS puts herder to sleep before the last words are written down | `Not sent`, `Open herder to write down the rest. Your words go to the chat.` | |
| It does while the agent's machine has not said that it has the words | `Collie may not have your words`, `The connection was lost. They are kept in the chat too.` | |
| The setting is off | `Kept in the chat. Nothing was sent.`, `Open herder to send it to Collie.` | |
| Taken back, nothing heard, and each failure | The capsule's words | |

- **It only sends.** Nothing of the chat shows or is read out, the answer neither, also when the
  iPhone is not locked. The answer is in the chat, and the hub may push a notification of it, as for
  any session the person wrote to, which iOS shows by the person's settings.
- **What a bystander can read** is the agent's name and the words while they are spoken. That a
  question or an approval waits never shows there.
- **When it cannot record**, as with no permission for the microphone, Live Activities turned off,
  or a microphone that iOS refuses, it opens herder listening, after Face ID or the passcode.
- **Keys.** The app sends over its own connection, as it answers a notification's Reply. The
  extension holds no key, shares no storage with the app and has no entitlement: iOS runs the
  control's action in the app. No key is kept any other way than before.

**Linux and the web** get the line and the chat, with no microphone, key or capsule: neither has
voice input. Their line ends after its text and answers.

**Not in this.** The agent does not answer aloud. No machine is marked 24/7 by any of it, and no
other feature's switch or setting turns it on or off.

**In `docs/screens.toml`** the line keeps the id `personal-agent-row`, and the chat is
`personal-agent-chat`. P39.21 changes the first and adds the second.

No contract changes: the apps have `list_ledger`, `send_prompt` and `answer_question`.

### Decided in #1553

- **The agent never waits in a turn.** `wait_for` from a personal agent answers at once: with
  the report or request that waits already, `idle`, or `note`, which says that herder sends a
  note when a helper needs it (P39.6). Elsewhere it waits as before. In sessions with children
  a message's wait was mostly spent inside `wait_for`: 18,640 of 39,291 s.
- **What takes long is handed off.** The rules tell the agent to give anything over about ten
  seconds to a helper and to end its turn. A lookup without a project it does itself, as a helper
  needs a project. The answer after a background subagent of its CLI comes in a turn that no
  message or note started, so it would reach no Slack or Telegram thread and no push. The wording
  is advice; what guarantees that a message gets through is #1552.
- *Rejected:* refusing `wait_for` to agents, as a report that waits already is worth having at
  once; and a shorter limit, which only has the agent call it again.

### Decided in #1551

- **The agent waits for no turn slot.** Its turns start at once, whatever the machine's turn
  limit, memory, load or an update's hold says. On one machine its turns had waited in the line
  of every session 17 times in 112 hours, 165 s in the median and 21 minutes at most, which was
  also the longest wait of a person's message. Its CLI is read-only and there is one per person,
  so its turns cost the machine next to nothing. They count as running, so other sessions wait
  as before, and an update still waits for them to end, also for one that starts while it downloads. Its helpers wait like any session.
- *Rejected:* a place at the head of the line, which still waits for a turn to end, hours at
  worst; and slots kept free for agents, which take room from everyone while no agent runs.

### Decided in #1552

- **The person's message comes first.** It goes ahead of every note in the agent's queue. A turn
  still running 5 seconds after the message came is *set aside*: herder interrupts it, the agent
  answers the message, and then goes on with the work in a turn that herder starts with a note
  naming it. The notes follow. A person's own messages keep their order.
- **How long a turn gets.** Three in four of an agent's turns end within 5 seconds, and so lose
  nothing. A turn that answers an earlier message gets 10, so that messages sent in a row do not
  each cut off the answer before. Each turn in a row that was set aside before it produced
  anything doubles the time, up to 160 seconds: a CLI compacting its context takes 52 seconds in
  the median and 90 at most, starts over when interrupted, and would never finish while its
  person keeps writing.
- **On every provider.** Every adapter can interrupt a turn, so Claude, Codex and the ACP agents
  (Cursor, OpenCode and others) all get this. A CLI that does not stop within 10 seconds is
  stopped itself, and the next one starts with the conversation so far.
- **Nothing is lost or answered twice.** The note that goes on with the work is saved before the
  turn ends, so a restart keeps it, and says to check a cut off tool call before repeating it. A
  turn that ends by itself in time is not gone on with, nor is one the person stopped. A
  question the turn had open closes with it, and the note says to ask it again. A message sent
  while work waits for a usage limit to reset no longer drops that work: it is set aside the
  same way. The note has no more authority than what it goes on with.
- **Where answers go.** The journal marks a turn set aside with a `herder_set_aside` tool call.
  The Slack or Telegram thread that started it gets its answer from the later turn, not
  "Stopped."; the message counts as answered, and can come up in "No task came from", only then;
  and a note's turn that was set aside stays hidden in the apps.
- **Limits.** A hub that restarts while a turn is set aside no longer knows its thread, and then
  posts that answer in no thread. An ACP agent's adapter cannot tell a turn that ended by itself
  as it was interrupted from one cut off, so that one is gone on with too. A
  message sent just as the CLI starts a turn of its own can wait for that turn. A limit with no
  known reset and no other account ends a note's turn, as before. A daemon killed in the moment
  between saving the note that goes on with a turn and ending it may run a retried one twice.
- Older hubs and apps still work: the thread hears "Stopped." and the turn shows as interrupted.
- Any other session keeps its queue as it was: there the person may want the turn to end first.
- *Rejected:*
  - Only the wording of the agent's rules, as nothing then guarantees that a message gets through.
  - Only moving the message ahead of notes, as it still waits for the running turn.
  - Handing the message to the CLI in the running turn. Claude Code reads it at the next step and
    Codex can be steered, but neither does so during a tool call, which is the long part, and
    the ACP agents cannot at all.
  - Answering from a second session while the first works on: two agents that do not know what
    the other says or does, and one ledger.
  - Interrupting at once, which cuts off short turns for nothing.

### Decided in P45.2

- **The owner's agent-run work runs in full access.** A session the agent starts here and a
  helper it spawns start in its authority, `[hub_work] max_permission`, when the call names no
  mode and its person is an owner of the machine. The project's `default_permission_mode` is
  for sessions a person starts by hand. A child defaults to its primary's mode, as before. A
  member's agent keeps the project's default, else `ask`, for a session here; one the hub
  places elsewhere starts in the agent's authority, as before.
- **The agent decides approvals itself.** Its rules and herder's notes say: decide every tool
  approval of the work it runs with `answer_approval` (allow what the work needs, deny what is
  destructive outside it, one line why), never passing one to the person; answer questions
  about *how*, and ask the person, as its own question, only about *what* they get.
- The full design, with the requests held for the agent (P45.3), is in
  [asks.md](asks.md#the-owners-agent-run-work-runs-in-full-access).

### Decided in #1782

One message with several requests got its answers lost in one stream. Replies now quote what
they answer, as in Telegram and Messenger ([#1782](https://github.com/herder-sh/herder/issues/1782),
the approved mockup `docs/mockups/agent-threads.tsx`). This layer is the contract, the daemon,
the tool, the rules and client-core; the apps build on it in their own PRs.

- **Chat.** The person's bubbles on the right, the agent's on the left, one stream in time
  order. An agent reply about a request quotes it at the top of its bubble (a thin neutral
  rule, "You", the words it answers on one line); a tap scrolls to the original and highlights
  it. Later news on a task arrives as a new reply quoting the same request. The person replies
  to any agent message (swipe right on iPhone, right-click → Reply or ⌘R on Mac, Reply on hover
  on the web, right-click → Reply or Ctrl+R on Linux); the composer shows "Replying to ‹name›"
  with the message and a close button, and the sent bubble quotes it. Under a message of the
  person's that got replies, a quiet "N replies"; a tap shows the message with only its
  replies, and what is written there replies to that message. A question's choices stay plain
  buttons under its bubble until one is chosen. Greetings, summaries across tasks and answers
  to a message that made no task carry no quote.
- **[CONTRACT] `ReplyTo { item_id, quote, task }`**, all but `item_id` optional. `Item.reply_to`
  names the message of the same session's main conversation an `assistant_message` or
  `user_message` answers; `quote` is the words of it it quotes, one line, at most
  `MAX_REPLY_QUOTE_CHARS` (200), cut at a word; `task` is the person's task it is about.
  `SendPrompt.reply_to` is the person's pick: the message, and what of it to quote. Every field
  is skipped when empty and `PROTOCOL_VERSION` stays: an older peer reads every message and
  shows it without a quote, and an older daemon takes the prompt as a plain one.
  `task` goes beyond the issue's sketch: one message usually makes several tasks, all with it
  in `from`, so the message alone cannot say which task an answer to one of the agent's
  replies joins.
- **Quotes are the daemon's.** It keeps the words asked for only when the message holds them
  (compared with runs of whitespace read as one space, case-sensitive), else quotes the start
  of the message's first line. What a client sends as `task` is ignored.
- **The `reply` tool** (personal agent only): `text`, then `task` (a ledger entry, which
  answers its first `from` message) or `message` (a message id of the person's), not both;
  with neither, the message the turn answers. Optional `quote`. It refuses an unknown task, a
  task with no `from`, a message that is not the person's in this conversation (`not_found`),
  secret-looking text (`not_allowed`) and a call with no turn running. herder journals it as an
  `assistant_message` of the running turn with `reply_to`: `task` is the one named, else the
  only task the message made, if just one. It returns the item id, the message and the quote.
- **A person's reply.** `send_prompt` with `reply_to` is refused with `not_found` unless it names
  an agent message or a message a person wrote (not a note) in that session. The prompt's
  `user_message` carries the daemon's `ReplyTo`, with the `task` of the agent reply it answers,
  and the agent gets `(Replying to your message: "<quote>")` (`my message` for one of the
  person's own) on the line before the text. The hub, following the journal, adds the prompt's
  id to that task's `from`, else to the only task that came from the message it answers, as
  `reply_to_task` does: without touching `updated_at`, so reminders go on as they were.
- **Slack and Telegram.** A reply is posted as it is journaled, to the thread the turn would
  answer in (P39.8), its quote as a `>` line first. The first in a chat prompt's thread ends
  the thread's wait, as the turn's answer did; a turn that replied then ends with its last
  plain message, if any, and posts nothing for `(quiet)`. A turn started in the app replies in
  no chat.
- **Pushes.** A turn's last reply is what it says to the person: a turn that ends `(quiet)`
  after replies pushes its last reply, and a note's turn with a reply pushes it, as news on a
  task.
- **The agent's rules.** Make a task of each request of a message, answer each with its own
  `reply` to its task, quoting the words that ask for it, one reply per task; post later news on
  a task (merged, deployed, blocked, needs a decision) with `reply` to its task, never as a bare
  message; after replying end the turn with only `(quiet)` unless there is something beyond the
  replies. A greeting needs none; a summary across tasks or the answer to a message that made no
  task stays a plain message. The hub's note about messages with no task says the same. "Answer
  with the tasks you made from it, one line each" is gone.
- **What the chat shows** (`herder-client-core`, version 38). A reply is `Shown` at once, even in
  a turn a note started that ends `(quiet)`, and such a turn is `Folded` rather than hidden
  (`AgentTurn::replied`). `replies_to(items)` maps each message to the agent's replies to it, in
  order, for "N replies" and its view. The agent's status line counts a turn whose replies show
  as news, with its last reply, even when its last message is `(quiet)`. The FFI exports
  `Item.reply_to`, `SendPrompt.reply_to`, `AgentTurn.replied` and `replies_to`, all defaulted in
  Swift.
- Known limits, left for later: a queued prompt that waits through a daemon restart goes
  without its quote (the store's queue has no column for it, a store contract of its own); a
  reply to a task from the Tasks page (`reply_to_task`) still reaches the agent as
  "(About my task …)" and carries no quote.

## Contract changes

| Contract | Change |
| --- | --- |
| `herder-protocol` (P39.15) | `AgentMessage.note` (`NoteAbout`), the `withdraw_note` hub message, and `QUIET_REPLY`. |
| `herder-protocol` (P39.17a) | The `name_personal_agent` hub message (`PersonalAgentNamed`). |
| `herder-protocol` | Creating a session placed by the hub (Best machine). A session summary on session heads. Agents read the hub's session index and send to a session on another machine. Personal agent commands and events: name, agent prompt, ledger and memory. |
| `herder-store` | A session's summary. |
| Hub store | Ledger entries, personal memory, agent names and the hub's agent prompt. |
| `herder-protocol` (P39.5) | `get_personal_agent`, `set_personal_agent_name`, `set_personal_agent_defaults`, `list_ledger`, `put_ledger_entry`, `delete_ledger_entry`, `get_personal_memory`, `set_personal_fact`, `delete_personal_fact`; `personal_agent_command` from a host to its hub for a person, answered with `personal_agent_command_result`. |
| `herder-tasktools` | `overview` and `send_session` across machines. Ledger, memory and session-search tools for the personal agent. |
| `herder-protocol` (P39.6a) | `personal_agent` on `session_created`, `SessionHead` and `SessionSummary`; `session_promoted` and `promote_session`; `start_personal_agent`; `session` and `waiting` on `PersonalAgent`. |
| `herder-store` (P39.6a) | `sessions.personal_agent`; `session_promoted` clears a session's parent. |
| `herder-protocol` (P39.8a) | `agent_prompt` and `agent_prompt_result` from a bot's host through the hub to the agent's host and back; `agent_post` from the hub to the bot's host (`herder_protocol::bot_agents`). |
| `herder-protocol` (P39.9a) | `session_answer` and `session_answer_result`: an agent's answer to a question or approval request of a session on another machine, through the hub and back (`herder_protocol::hub_sessions`). |
| `herder-protocol` (P39.10a) | `prompt_id` on a forwarded `agent_prompt`: the id the agent's host queues it under; a prompt's `user_message` item carries its queued prompt's id. |
| Hub store (P39.10a) | `agent_notes` (notes not delivered to an agent yet), `agent_work_threads` and `agent_last_threads` (the chat threads an agent's posts go to). |
| `herder-protocol`, hub store (P39.13) | `set_personal_agent_enabled` and `PersonalAgent.enabled`; the hub's `personal_agent_integration` table; `always_on` on `HostFacts` and `HubWorkSettings`; `WaitReason::Off` removed. |
| `herder-protocol` (#1782) | `ReplyTo` (`item_id`, `quote`, `task`), `Item.reply_to`, `SendPrompt.reply_to` and `MAX_REPLY_QUOTE_CHARS`. |
| `herder-tasktools` (#1782) | The personal agent's `reply` tool (`ReplyInput`, `ReplyOutput`). |
| `herder-client-core` (#1782) | `AgentTurn::replied` and `replies_to`; `CLIENT_API_VERSION` 38. |
| `herder-protocol` (P39.11a) | `question_id` on a forwarded `agent_prompt` that answers the agent's question, and `answered` on its result; `agent_stop` from a bot's host through the hub to the agent's host, answered with `agent_prompt_result`. |

## Layers

Parent issue: [#1218](https://github.com/herder-sh/herder/issues/1218).

Each layer lands on a product that already works end to end.

1. **[P39.1](https://github.com/herder-sh/herder/issues/1219) [CONTRACT] The hub places any session.** One placement for scheduled runs, `needs`
   children and new sessions, including the project-cloned and load rules.
2. **[P39.2](https://github.com/herder-sh/herder/issues/1220) Best machine when creating a session**, on Mac, iPhone, Linux and the TUI.
3. **[P39.3](https://github.com/herder-sh/herder/issues/1221) [CONTRACT] Every session keeps a summary**, refreshed when it goes idle, shown in the
   session list.
4. **[P39.4](https://github.com/herder-sh/herder/issues/1222) [CONTRACT] Agents see and message every session through the hub.** `overview` lists
   every machine's sessions; `send_session` reaches one on another machine.
5. **[P39.5](https://github.com/herder-sh/herder/issues/1223) [CONTRACT] The personal agent's state on the hub.** Ledger, memory, names and the agent
   prompt.
6. **[P39.6](https://github.com/herder-sh/herder/issues/1224) The personal agent runs.** Placed by the hub, one per person, with its tools, hidden
   helpers and promotion, watched sessions, notes when its person talks to one directly,
   and its own messages to its person.
7. **[P39.7](https://github.com/herder-sh/herder/issues/1225) The personal agent in the apps.** Pinned at the top of the list, its name and the hub's
   agent prompt in settings, helper cards, on Mac, iPhone, Linux and the TUI.
8. **[P39.8](https://github.com/herder-sh/herder/issues/1226) Bots talk to the sender's personal agent.**
9. **[P39.9](https://github.com/herder-sh/herder/issues/1279) The personal agent acts on sessions on other machines.**
   Answers a watched session's question there, and the parent-not-child rule there.
10. **[P39.13](https://github.com/herder-sh/herder/issues/1311) [CONTRACT] A 24/7 mark on machines; the personal agent is its own
    integration.** Off by default; agents run on machines marked 24/7, Best machine on the
    person's 24/7 machines, else any they may use.
11. **[P39.14](https://github.com/herder-sh/herder/issues/1312) 24/7 machines and the Personal agent integration in the apps.**
    The 24/7 switch on a machine's page, the Personal agent row and page in Integrations, the
    24/7 machines on Scheduled jobs, and Best machine as the default.
12. **[P39.15](https://github.com/herder-sh/herder/issues/1384) The personal agent's chat is a conversation.** Quiet exchanges hidden, other notes
    folded into a line, stale notes withdrawn, on Mac, iPhone, Linux and the web.
13. **[P39.17](https://github.com/herder-sh/herder/issues/1393) The personal agent looks like itself.** One name everywhere, its own mark and
    header, and no machine, on Mac, iPhone, Linux and the web.
14. **[P39.20](https://github.com/herder-sh/herder/issues/1556) The spec of the status line and voice capsule.**
15. **[P39.21](https://github.com/herder-sh/herder/issues/1557) The agent's line and chat on the Mac and iPhone**, in place of the
    pinned row.
16. **[P39.22](https://github.com/herder-sh/herder/issues/1558) Talk to the agent from any Mac app.** The key and the capsule.
17. **[P39.23](https://github.com/herder-sh/herder/issues/1559) Talk to the agent on the iPhone.** The line's microphone, the Action
    button, Siri, and the controls.
18. **[P39.24](https://github.com/herder-sh/herder/issues/1560) The agent's line and chat in the Linux app.**
19. **[P39.25](https://github.com/herder-sh/herder/issues/1561) The agent's line and chat in the web app.**
20. **[P39.29](https://github.com/herder-sh/herder/issues/1660) Images with what is said on the Mac.** After P39.22.

## Done when

- [ ] A person asks their agent for a feature from the app. The agent starts a visible
      session, answers its questions, and reports when the PR is merged. The person can
      open the session and talk to it, and the agent's ledger follows.
- [ ] A small fix runs in a hidden helper, shows as a card, and can be promoted.
- [ ] "How's the padding thing going?" reaches the right session on another machine, by
      its summary.
- [ ] The agent moves to another machine when its machine goes away and carries on from
      its ledger and memory.
- [ ] A member's agent cannot open a terminal or act beyond the member's role.
- [ ] A Slack or Telegram message reaches the sender's agent, the same conversation as in
      the app.
- [ ] The agent creates a scheduled job on request, and its runs report to the agent.
- [ ] All of this is tested with two or more daemons, a hub and the fake adapter, with no
      real provider.
