# P43 · The personal agent's to-dos

A person sends their personal agent many requests at once and loses none. Each request
becomes one or more **to-dos**. The agent keeps working until each to-do is done with a
checked result, and the person sees the list in the apps.

To-dos are the personal agent's **ledger** ([personal-agent.md](personal-agent.md), Decided
in P39.5), grown in place. No second store is added. They are not the tracker tasks of P42
(`list_tasks`), but a to-do can link to one.

## Decisions

### A to-do

- A to-do is a ledger entry. In code and on the wire it stays `LedgerEntry`, and the apps
  call it a **to-do**.
- One request can become one to-do or ten. A to-do and a session are not one to one: a
  to-do lists any number of **sessions**, and one session can appear on several to-dos.
- The new fields are:
  - `from`: the prompt ids of the person's messages it came from
  - `refs`: links to what it is about, such as a Basecamp to-do, a Jira issue, or any URL,
    each with an optional kind and title
  - `evidence`: what shows it is done
  - `blocked_on`: what it waits for, one of: a session, a question to the person, a **PR**
    (waiting on CI or a review), or a free-text outside wait
- A new status, **open**, means created but not yet worked on. The statuses are open,
  active, blocked, done and dropped.
- **References are links only.** herder creates, comments on and completes nothing in
  Basecamp or Jira for a to-do. A ref's kind and id leave room to do that later.

### Nothing is lost

- The hub knows the prompt id of every message it forwards to the agent. When the turn a
  message started ends and no to-do names that prompt id in `from`, the hub sends the agent
  **one** note listing those messages: add a to-do, or answer `(quiet)` when one needs none.
  A burst of messages gives one note. Each message is noted at most once.
- That check only finds a message with no to-do at all. So the agent's rules require it to
  go through the whole of each message and answer with the to-dos it made from it, one line
  each. A request it missed then shows in its reply, where the person can catch it.
- The hub's capture and pick-up notes are **agent notes**, like the notes about sessions. The
  personal agent's chat hides them, as it hides other agent notes and quiet replies.
- The check reads the hub's own records. A compaction or a restart of the agent loses
  nothing.

### The loop

- A to-do is **idle** only while none of its sessions is running. The end of one of its
  sessions is not a sign that the to-do is done: the agent gets a note about that session as
  today, and the to-do stays as it is until the agent changes it.
- An open or active to-do that is idle, and that has not changed for 15 minutes, brings the agent back to it with a note. The gap then grows to 60 and then 240
  minutes. After the third note the hub sends no more and marks the to-do **stalled**,
  which the person sees.
- A blocked to-do gets no notes and is never marked stalled. The agent gets one note when
  what it waits for moves: the session it is blocked on ends, its question is answered, or
  its PR's state changes (checks finish, a review comes in, it merges or closes), as the hub
  already tracks PRs. A free-text wait gets one note after 24 hours, so it is looked at
  again.
- Any change to a to-do resets its notes.

### Done is checked

- `done` is refused unless the to-do has `evidence`: a merged PR, a deploy, or an answer
  given.
- A PR URL given as evidence must be merged. The hub checks this against the PR state it
  already tracks.

### Migration

- A store migration adds the new columns. Existing entries keep their status, get empty
  `from`, `refs` and `evidence`, and their session becomes the first of their `sessions`.

### In the apps

- The person sees their to-dos on Mac, iPhone and Linux. The web is `todo` until P40 picks
  it up. Each to-do shows its status, sessions, refs, evidence and the message it came from.
- Where the list lives, whether the person can tick or drop a to-do themselves, and whether
  a stalled to-do sends a push notification are open questions for the owner (below), and
  are settled before P43.3.

### Open questions for the owner

1. Should to-dos be a third section of the Tasks screen, or a screen of their own next to
   the agent's chat? Proposed: the Tasks screen, so there is one to-do list.
2. Can the person tick, drop or add a to-do in the app, or only through the agent?
   Proposed: tick and drop in the app, with the agent getting a note.
3. Should a stalled to-do send a push notification? Proposed: no, only the mark.

## Work items

| Item | Scope |
| --- | --- |
| [P43.1 · [CONTRACT] To-dos in the ledger](https://github.com/herder-sh/herder/issues/1380) | `LedgerEntrySpec` gains `sessions`, `from`, `refs`, `evidence`, `blocked_on` (session, question, PR or text) and status `open`, all compatible with older peers. Hub store migration. |
| [P43.2 · The hub keeps the agent on its to-dos](https://github.com/herder-sh/herder/issues/1381) | The uncovered-message note, the stalled-to-do notes with backoff (idle only when no session runs), the blocked wake-up including PR state changes, the rule to list a message's to-dos back to the person, both notes hidden as agent notes, the done check, and the agent's rules and `ledger` tool text. |
| [P43.3 · To-dos in the apps](https://github.com/herder-sh/herder/issues/1382) | The person's to-dos on Mac, iPhone and Linux, as settled by the open questions. |
