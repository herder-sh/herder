# P45 · Asks reach the owner only when they must

Parent issue: [#1664](https://github.com/herder-sh/herder/issues/1664).

An **ask** is an open question or approval request of a session: asked and not yet answered,
withdrawn, or ended with its turn. This phase settles two things:

- **Who decides an ask.** The owner's own work runs without tool approvals, and the owner's
  personal agent decides whatever is left. Only product decisions reach the owner.
- **Where the owner sees the asks that do reach them.** Every surface reads one hub list.

## Decisions

### The owner's agent-run work runs in full access

- **Agent-run work** is a session the personal agent started (`start_session`, either here or
  placed), a helper it spawned, and every child of one of those.
- A personal agent whose person is an **owner** of the machine starts its sessions and helpers
  in its authority when the call names no mode. Its authority is its permission cap,
  `[hub_work] max_permission`, which is `full_access` unless an owner changed it. The project's
  `default_permission_mode` doesn't lower that default: it is for sessions a person starts by
  hand.
- A child's mode defaults to its primary's, as it already did. It is lower only when the
  `spawn` call names a lower mode. A child the hub places elsewhere (`needs`) keeps that mode,
  capped by its machine's `max_permission`.
- A **member's** agent keeps today's defaults: the project's default, else `ask`, capped by its
  authority. So do sessions a person starts by hand, on any machine.
- *Why safe:* only the owner's agent gets this, and only on machines the owner owns. An owner
  can already start any session in `full_access`. Provider login tokens stay out of reach, as
  everywhere.

### The agent decides before the person

- A request of agent-run work that goes to the user is first **held for the agent**. Such a
  request is one beyond the primary's authority, one the primary escalated or let time out, or
  any request of a session with no primary. The hold applies only while all of these are
  true:
  - the session acts for an **owner** of its machine;
  - that person's agent runs, or is being placed;
  - the request isn't a secret's (`store_secret`, `request_secret`). Only the person holds a
    secret's value;
  - the session isn't the agent's own. The agent's own requests are for its person.
- The hub sends the agent a note about each held request, as it notes a watched session's
  requests. That now includes requests of the children of watched sessions and of helpers. The
  agent answers with `command answer_approval` or `answer_question`, across machines through
  the hub (P39.9).
- **The agent's rules:** it always decides tool approvals itself: allow what the work needs,
  deny what is destructive outside the work, and say why in one line. It answers questions
  about *how*. A question about *what* the person gets goes to the person as the agent's own
  question in its chat. The agent then answers the child with what the person said.
- A held request goes to the person anyway when the agent hasn't settled it within
  `AGENT_TIMEOUT` (10 minutes), or once its agent stops running.
- Any person who may answer can still answer a held request in its session, as today. The
  first answer wins.
- A request in a member's session, or one in work the agent doesn't run, goes to the person at
  once, as today.

### One list of the person's asks

- The hub keeps **`pending_asks`**: every ask that waits for a person. It is built from the
  journals as they replicate. It includes the asks routed to the user and not held for the
  agent, and the personal agent's own questions. An ask leaves the list once it is answered by
  anyone, withdrawn, or its turn ends.
- Each client gets the asks its person may answer, the asks of sessions it may see: on
  machines where the person is an owner or a member. The hub sends the whole list when a
  client connects, and again each time the list changes for that person.
- `PendingAsk` carries what a card needs without opening the session: the host, the session,
  its primary, its project, the session's title or task, the person's ledger task whose
  sessions include the session or its primary (`entry_id`), the request (an approval with its
  summary and secret fields, or a question with its text, choices and `multi_select`), the
  escalation reason, and when it was asked.
- **Answering:** `answer_ask { host_id, session_id, answer }` takes the same `answer` as a
  host's `session_answer` (`SessionAnswerBody`). The hub forwards it to the session's host for
  the client's person, as it forwards an agent's `session_answer`. It answers `applied`, or
  refuses with `not_found`, `unavailable` (the host's `host_busy`) or `forbidden` (its
  `not_allowed`). Answering a secret's request needs the
  value, which the hub never sees. Its card opens the session's own secret sheet instead.
- `herder-client-core` keeps each hub's list as a live value, `Machine.pending_asks`, empty
  while not connected. It sends `answer_ask` with `answer_ask`. The FFI mirrors both.

### Where the asks show

One list feeds every surface, so an answer anywhere clears the ask everywhere.

- **Tasks board, Needs you column:** one card per ask. It is the card of the ask's task when
  `entry_id` names one, else a card for the session that asks. The card shows the ask's one
  line and its answer: Allow and Deny for an approval, the choices or a reply field for a
  question, and Open for a secret's request. It sits above the column's ledger-computed cards.
  A task that both asks and has a `needs_you` reason shows the ask.
- **The project's view** shows its sessions' asks at the top, in the same row style. These are
  the asks whose `project_id` is the project.
- **The personal agent's line and panel** name the oldest ask from the list when the agent has
  none of its own. Its request rules from P39.20 still apply.
- **Notifications:** the hub pushes a notification when an ask joins a person's list, and only
  then. So a held ask doesn't notify, but one whose agent timed out does. The Mac and Linux
  apps post a local notification for each new ask while they run.
- **Sessions list:** the Needs you group counts a session only while it has an ask on the
  list, while a hub is connected.
- **The web app (P45.6)** has the same surfaces, and its Hub › Needs you lists every ask as a
  row too. It notifies through the browser: while the page is hidden, once per ask, and only
  after the person allowed it with Turn on, which Hub › Needs you offers while asks wait and
  the browser has not asked yet. Its Sessions list still counts a session that needs a login
  or whose turn failed: neither is an ask.
- Design: restrained and native (`apple/HerderKit/DESIGN.md`). No tinted or amber surfaces, no
  glows, and no card in a card. An ask reads as a row with plain buttons.

## Decided in P45.3

- **Agent-run work, as the hub tells it:** the session or its primary is in a live task of the
  person's ledger (open, active, checking or blocked), or its primary is the person's agent (a
  helper). A session the agent started with `start_session` is on its ledger.
- **Whom a session acts for:** the user who prompted it last, or, for a child on its primary's
  machine, its primary's, as the session's own machine tells it. A session nobody prompted acts
  for the person whose work it is.
- **A machine's owners and members** are those it last reported to the hub (`host_facts`). Until
  a machine has reported them since the hub started, its asks wait undecided and are on nobody's
  list.
- **The timeout** counts from when the ask went to the user: when asked, or when escalated.
- **A personal agent's own asks** go to its person only, not to everyone on its machine.
- **Notes about children:** the hub notes the agent about a held ask of a child of a watched
  session, and takes the note back once the ask is settled. It notes only such asks, not the
  child's turns. Asks of watched sessions and helpers are noted as before.
- **Pushes:** a `needs_you` push no longer fires for a question or approval request: the ask
  pushes as it joins a person's list, to that person's devices only. A failed turn still pushes
  as `needs_you`.
- **The daemon's escalation `Notifier`** has no implementation outside tests, so nothing beyond
  the hub's pushes reaches the owner for a held ask.
- **After a restart** the hub reads back the asks of sessions whose status is `needs_you` or
  `running`, from their latest 2,000 events. An ask it listed before does not push again: one
  that was not held for an agent, or whose time with the agent had run out. Its agent is not
  noted again: the hub kept the note. Until the hub has read its agents back, every agent counts
  as running.
- **`answer_ask`** answers `not_found` for an ask the hub does not hold open, and waits up to 30
  seconds for the session's machine.

## Contracts

| Contract | Change |
| --- | --- |
| `herder-protocol` (P45.1) | `PendingAsk`, `AskRequest`; server message `pending_asks { asks }`; client command `answer_ask`. |
| `herder-client-core` (P45.1) | `Machine.pending_asks`, `answer_ask`. |

## Work items

| Item | Scope |
| --- | --- |
| [P45.1 · [CONTRACT] Pending asks](https://github.com/herder-sh/herder/issues/1665) | Protocol types, schema, client-core and FFI, this spec. |
| [P45.2 · The owner's agent-run work runs in full access](https://github.com/herder-sh/herder/issues/1666) | Daemon `start_session` and helper defaults, the agent's rules. |
| [P45.3 · The hub's pending-asks list, held for the agent](https://github.com/herder-sh/herder/issues/1667) | The hub list, the hold, the notes about children, `answer_ask`, pushes. |
| [P45.4 · Asks on Mac and iPhone](https://github.com/herder-sh/herder/issues/1668) | The Needs you column, the project view, the agent line, notifications, the Sessions list. |
| [P45.5 · Asks on Linux](https://github.com/herder-sh/herder/issues/1669) | The same, on Linux. |
| [P45.6 · Asks on the web](https://github.com/herder-sh/herder/issues/1670) | The same, in the web app. |
