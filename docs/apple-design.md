# herder Mac and iOS design

Status: the spec for the Apple apps (P7.20), written against the apps as they are on `main`
after P7.19. One SwiftUI codebase, `apple/HerderKit`, runs on the Mac, the iPad and the iPhone.
This spec says how each screen lays out per size class, so the phone stops drifting from the
Mac. It keeps the visual style: the dark, T3-like palette in `Design/Theme.swift` stays.

[`docs/tui-design.md`](tui-design.md) is the TUI's spec. Where the two overlap they use the
same concepts and names: machines, projects, sessions, children, needs you, the state glyph set,
approvals and questions, PRs, terminals. Where the apps differ from the TUI, this spec says so.

Every rule names the HerderKit type that implements it. A rule the code does not follow yet is
listed in §10 with its follow-up todo.

**Reading guide (about 10 minutes):** §1 for the decisions, §3 for the layouts, and the
screenshots in [`docs/screenshots/p7-20`](screenshots/p7-20).

---

## 1. Decisions at a glance

1. **One information architecture everywhere.** Board, Projects, Usage, Skills,
   Hub (machines, with a hub inside, and people), Bots under Chats, a session, and settings sheets. The Mac, the iPad and the iPhone show the
   same sections with the same names; only the navigation chrome changes (§3).
2. **Three layouts, chosen by width, not by device.** `FleetView` picks the layout from the
   horizontal size class; `ListAndSession` picks list-beside-session from the pane's width.
   - **Regular** (Mac window, iPad full screen or wide split): sidebar, list pane, session.
   - **Narrow regular** (a Mac window or iPad pane under 820 pt of content): sidebar, then the
     list *or* the session with a Back button.
   - **Compact** (iPhone, iPad slide-over and narrow split): a tab bar and navigation stacks;
     a session is pushed full screen.
3. **The session view is the same view everywhere** (`SessionView`): header, transcript, pinned
   request, composer. Only its secondary panes move: beside the chat on regular width, in a
   sheet on compact width (§6).
4. **Nothing is ever wider than the screen.** No fixed width over 320 pt on iOS outside a
   regular-width branch; content columns cap at 760 pt and centre (§5.2).
   `ContentWidthUITests` walks the demo's tabs, Hub pages, a sheet and a session on an iPhone
   at XXXL Dynamic Type and fails on anything past the screen's edge; the apple workflow
   uploads the screens it draws (`ios-screens-*`).
5. **Lists put live work first.** Needs you, then running, then idle; archived sessions go in a
   collapsed **Archived** group at the end; children sit under their parent (§4.7).
6. **State is a glyph plus a colour, never colour alone** (`StatusGlyph`), the same set on every
   row, header and card, as in the TUI.
7. **Touch is first-class on iOS.** 44 pt hit areas on iOS and iPadOS; the Mac keeps its
   denser 28–34 pt controls (§7).
8. **Dark only for now.** `HerderScene` forces `.dark`; the light e-ink palette in `Theme`
   stays defined for later.

---

## 2. Information architecture

### 2.1 Sections and their TUI names

| app section | what it holds | TUI equivalent | component |
|---|---|---|---|
| **Board** | every open task tree across all machines, by day, cleared by archiving | board | `BoardView` |
| **Projects** | every project with its sessions, children under parents | sidebar *projects* tree | `ProjectsView` (iPhone), `ProjectSessions` (Mac/iPad) |
| **Usage** | tokens and API-equivalent dollars over a period, per account and model | — | `UsageView` |
| **Skills** | the skill library on every machine, and a session's project skills | — | `SkillsView` |
| **Hub** | what needs you, each with its fix; the hub with the machines that sync to it; your devices; the people | fleet + accounts | `HubView` |
| a hub's page (inside Hub) | a hub's hosts, how current each is, and its secrets | fleet, host grouping | `HubPage` |
| **Session** | one session: transcript, request, composer | session pane, chat tab | `SessionView` |
| Terminal | owner-only shells in the session's worktree | term tab | `TerminalPane` |
| **Bots** (under Chats) | the bots' conversations, a section a bot, apart from your own chats; their settings one step in | — | `BotSessions`, `BotSettingsView` |
| Inspector | the session's events and stats | details panel | `SessionInspector` |
| Settings | per machine and per project, as sheets | dialogs | `MachineSettingsSheet`, `ProjectSettingsSheet` |
| New session | pick a project, then an empty chat whose first message creates it | `n` dialog | `ProjectPicker`, `DraftSessionView` |

There is no app-wide settings screen: herder's settings belong to a machine or a project, so
they open from that machine's or project's row (`SidebarRow`'s gear, `MachineCard`'s gear,
the project header's gear).

### 2.2 Names in the UI

- Sections are written in title case in the chrome ("Add Account", "New Session") and as
  `SectionHeading` capitals inside panes ("NEEDS YOU 2", "ACTIVE", "RECENT", "ARCHIVED").
- The product is always lowercase `herder`.
- A session is named by its title; its branch shows in monospace (`Theme.monoSmall`) as a
  secondary line, never instead of the title.
- A child session is "Agent of ‹parent›" (`ChildBanner`), as the TUI's task child.

---

## 3. Size classes and navigation

| | Mac window / iPad regular | narrow regular (< 820 pt content) | iPhone / compact |
|---|---|---|---|
| frame | `DesktopShell` | `DesktopShell` | `FleetView.tabs` |
| navigation | sidebar: rail (76 pt) or full (228 pt) | same | tab bar: Board · Chats · Projects · Hub |
| section switch | sidebar rows; the pane title's menu (`Switcher`) | same | tabs |
| list | 380 pt pane beside the session (`ListAndSession`) | full width until a session opens | full screen, `NavigationStack` |
| session | fills the rest | replaces the list, with **Back** | pushed; tab bar hidden |
| inspector | 300 pt side pane in the session | side pane | sheet (§6) |
| new session | `ProjectPicker` sheet, draft in the session pane | same | sheet, then the draft full screen (`fullScreenCover`) |
| object pages (§8.5) | the main area, under a breadcrumb; ⌘[ goes back | same | pushed on the tab's stack |
| sheets | centred, 560 pt wide (`SheetScaffold`) | same | system sheet, full width |

Rules:

- **The size class decides, not the platform.** `FleetView` shows `tabs` when the horizontal
  size class is compact and `DesktopShell` otherwise, so an iPad in slide-over gets the iPhone
  layout. Code that differs per layout reads `horizontalSizeClass`, not `#if os(iOS)`, unless
  the difference is a platform API (AppKit text view, hover, keyboard shortcuts).
- **The sidebar** (`Sidebar`, `SidebarRail`) is grouped: what the user works on (Board, Chats, then Bots with a row per bot, §4.2.1), then **Workspace** (Providers, Skills, Hub; a hub's page opens inside Hub), then the
  projects, and at the foot, only when it is worth saying, the stalled-work line (`StalledWork`). It starts collapsed to
  the rail (`sidebarCollapsed`), which leaves the width to the session and lists the same
  things in the same order; ⇧⌘\ toggles it. The window's traffic lights sit in its top bar
  (`Sidebar.topBar`, 52 pt on the Mac).
- **A row shows only live state**: an amber count of what waits for the user, a blue count
  of what is running, nothing when quiet (`SidebarRow`). A project's state glyph, idle or
  done, is not shown there.
- **Projects are in the user's order** (`ProjectOrder`). Dragging a project onto another puts
  it in that one's place and switches the sort to Manual, the default; the ⇅ menu also sorts by
  Recent activity, Needs you first (waiting count, then running count, then recency) or Name.
  The sort and the manual order are saved per device (`projectSort`, `projectOrder`), and the
  pane title's `Switcher` lists projects in the same order. Projects with no activity for 30
  days (`ProjectGroup.quiet`) fold under "N more", unless one waits for the user or is open.
  The sessions no project holds yet stay last.
- **The machines are not in the chrome** (P26.7). The old footer, a dot per machine, "4
  machines · 1 offline" and a popover of each machine's state, told the user nothing they would
  act on: the dots and the count never change what you do, a laptop asleep is expected, each
  machine's state and its page are one click away in Hub, and the popover's "Open Hub"
  repeated the sidebar's row. So the foot of the sidebar is empty while all is well.
  It says one thing, in one quiet line, when it matters: a machine that open work runs on is
  offline (`StalledWork`). Open work is a session that was running, waiting for capacity or
  waiting for you when the machine was last heard from (`MachineSummary.openWork`; the
  client keeps a machine's sessions through a drop). The line is the offline mark
  (`ConnectionMark`) and the sentence, in the secondary colour: "devbox is offline · 2 sessions wait on it",
  or "2 machines are offline · 5 sessions wait on them". It opens the machine's page in Hub,
  or Hub when it names more than one. A machine still connecting, a hub, and a machine with
  nothing open say nothing. On the rail it is the mark alone, the line in its tooltip. On the
  iPhone the same line sits at the foot of the Board, over the tab bar, and opens the same
  page on the Hub tab; nothing shows there while all is well.
- **The list pane** is 380 pt (`ListAndSession`). ⌘\ hides it to give the session the whole
  width (`listHidden`); with no session open it always shows.
- **The pane header** (`Pane`) is a `PageHeader` (§8.4): the title (a menu of sections and
  projects, `Switcher`), the page's live status on its own line under it (shortened in a
  narrow pane to "1 needs you · 238 tasks", never cut), the pane's actions on the right as
  header controls (§8.4), then a search field where the pane lists sessions.
- **The tab bar** on compact width has the same sections as the sidebar: Board (badged with the
  request count), Chats (with Bots as its second switch), Projects, Hub (badged amber with what
  needs you). Skills, Providers and a hub's page show inside Hub. Each tab is its own `NavigationStack` (`boardPath`,
  `projectsPath`), so switching tabs keeps each tab's place.
- **A project reopens its last session** (`ProjectMemory`). Each project remembers, per
  device and by its id, the session last open *inside it*: selected in its pane on the Mac and
  iPad, or pushed from its screen on iPhone. A session opened anywhere else (the Board, Chats,
  a link, a notification) counts once it is viewed inside the project. Switching to the project
  opens that session beside its list; on iPhone it is pushed over the project's screen, so Back
  returns to the list, and coming Back to the list does not push it again. A session gone or
  archived is forgotten, and the project opens on its list as before.
- **Back always returns to where the user came from**: the stack's back button on iPhone,
  `ListAndSession`'s Back on narrow regular, `ChildBanner`'s Back (⌘[) from a child to its
  parent, a page's breadcrumb (`PageTrail`, ⌘[) to what it opened over.

Screenshots: `mac-home.png` (rail), `mac-sidebar-expanded.png`, `mac-narrow.png`,
`ios-home.png`; the stalled-work line in `stalled-work-mac.png`, `stalled-work-rail-mac.png`,
`stalled-work-none-mac.png` (all well: nothing)
and `stalled-work-iphone.png` (`StalledWorkScreenshotTests`).

---

## 4. Lists and sections

### 4.1 Board

The app opens on the Board (§4.8): it is the home screen.

### 4.2 Projects and Chats (`ProjectsView`, `ProjectSessions`)

A project's pane (Mac, iPad) or screen (iPhone), and Chats, list their tasks with the Board's
rows (`TaskListRow`, §4.8), filtered to the project: the state glyph, the title, an activity
line with the agents that unfold under it, and the age. The line names the branch, after the machine while the list's
sessions run on more than one machine (`ProjectSessions.spansMachines`), then what the task is
doing; a waiting dot replaces the old Needs you section.

- **Sections** come from the sort menu (`BoardSortMenu(BoardSort.sessions)`, kept in
  `sessionsSort`, apart from the Board's): Created, the default, a section a day of the top
  session's ULID, newest first; Recent, a section a day of last activity; Name, one untitled
  run by title.
- **Archived · N** ends the list, collapsed; it opens to the archived tasks, dimmed, their circle
  filled.
- **Archiving** works as on the Board: the circle, a swipe on iOS or the context menu archives
  the top session and so its tree, with the toast's Undo and ⌘Z.
- **Header:** the project's tile (`ProjectIcon`), name, and its live status rather than its
  machines (`ProjectSessions.status`): "1 waiting for you · 3 working · 156 sessions", after
  the rolled-up state glyph, with the sort menu, settings and New Session. The iPhone's Projects
  list says the same status under each project's name.

### 4.2.1 Bots (`BotSessions`)

A bot is a way into chat, so Bots lives with Chats, as its own section, never mixed into your
chats: on the Mac and iPad the sidebar's **Bots** row sits under Chats with a row per bot
under it; on the iPhone it is the second switch of the Chats tab (Mine · Bots). It lists the
conversations people started with the bots, a section a bot, newest created first (§4.7), not
by activity (§4.7's rows, the person and the
place in the activity line), counted by what waits for you.

Bots keeps the conversations; the bots themselves are managed in **Integrations** (§4.11). The
pane's gear (the toolbar's on iPhone, while Bots shows), for owners, opens Integrations: the
Mac selects its section, the iPhone pushes it (`Page.integrations`). A single bot's gear opens
its page (`BotPage`) directly. **Add Bot** stays in the pane's header on the Mac. Screenshots:
`mac-bots.png`, `mac-bots-session.png`, `ios-bots.png` (`ScreenshotTests`).

### 4.3 Pull Requests

The apps have no Pull Requests section (unlike the TUI's prs view), and nothing counts PRs
across sessions. A session shows its PRs as text: the chip in its header (§5.1) and the badges
on its row.

### 4.4 Hub (`HubView`, `MachinesView`, `HubPage`)

Hub shows how your herder is put together, in the words herder.sh uses: your **devices**
(the apps) reach your **machines**, and the **hub** keeps what should outlive any one machine.
It is the sidebar's **Hub** row under Workspace and the iPhone's fourth tab, badged amber
with how many things need you (`HubCount`). Every element is something you act on or need to
understand your setup; what only diagnoses a machine is on that machine's page (§8.7).

Its header reads "2 need you" or "Everything is set up", and has **Add a Device**
(`AddDeviceSheet`) and **Add a Machine**, with AWS Sign-in while a machine has a profile. In
order, the page has:

- **Needs you** (`NeedsYouSection`), only while something does: a card per item, its mark in
  amber, what happened in a line, and the one button that fixes it, beside the text on the Mac
  and under it on the iPhone (`NeedsYouCard`). Only real actions are here, and only they count
  in the badge (`HubProblem.found`): machines that still know you by an earlier setup
  (Approve…), your other Mac or iPhone missing from a machine you own (Add a Device), an
  account signed out on a machine you own (Sign In…, its Account page). A machine that is
  offline needs nothing.
- **Hub and machines** (`MachinesView`, from `SetupStructure`): the page's centre, drawn as
  the structure it is.
  - The **hub** is one card (`HubCard`): its name, whether this device is connected to it,
    and two lines. The first says how far it is reached and at which address, whatever
    exposes that address (a port forward, a reverse proxy, a tunnel, a VPN): "Reachable from
    anywhere, at hub.example.com", "Reachable over your VPN, at hub.tail1234.ts.net" or
    "Reachable on its network only" (`AddressScope`, by what its addresses name). The second
    says what it keeps, "Keeps copies of 7 sessions, your secrets and provider
    logins". It opens the hub's page. A hub your machines sync to that this device has not
    signed in to is the same card, saying who syncs to it, with **Sign In**.
  - The **machines that sync to it** hang under the card from a thin rail (`HubRail`), one
    row each (`MachineCard`): the name, "this Mac" on the one this app runs on, "Member"
    where you are not an owner, and how this device reaches it, said quietly with a small
    mark: its route when connected (green dot), **Local network**, **Tailscale**, **Tunnel**,
    **Internet** or **Through <hub>** (through the hub's relay; §5.9), **Connecting…**, **On another network** (the hub hears from it, this device does
    not) or **Offline** (a grey ring, never red: a laptop asleep is
    expected). A machine with sessions running says "3 running". A row opens the machine's
    page.
  - **Other machines** follow, without the rail, with one line under them: they don't sync
    to the hub, and an owner turns it on from the machine's page.
  - With no hub, the section is **Machines**, and one line says what a hub would add, with
    **Add a hub…**.
- **Remote access** (`RemoteAccessSection`, §4.4.1): one card that says in a line how this
  fleet is reached from outside home, "Reachable from anywhere through the hub" when all is
  well. It opens the Remote access page. Each hub has its own remote access: with several
  hubs, a card per hub, its name leading ("draugelis-hub · Reached at home only…"), each
  opening that hub's page (`HubsRemoteAccessSection`).
- **Updates** (`UpdatesSection`), only while there are any: a quiet row each for a newer
  herder ("herder 0.21.0 is out", Update) and newer provider CLIs ("Claude and Codex have
  updates", Update All). An update never needs you, so it is not a card and not in the badge.
- **Your devices**: a row per Mac, iPhone and terminal signed in as you, this one marked
  "This device", each with how many machines it is on. The rows open the You page (§8.9),
  where passkeys, sign-out and recovery are.
- **People** (`PeopleSection`, `PeopleView`): one row per person, you first, with the line that
  says where they can do what ("Owner of every machine", "Owner on draugelis · member
  elsewhere") and a role menu: Owner on all my machines, Member on all my machines, Different
  per machine…. A row opens the person's sheet (`PersonSheet`): Owner on all, Member on all or
  Per machine, each machine's role under Per machine, their devices with Sign Out…, "This is
  me…" to fold a duplicate of you into you, and **Remove** at the bottom left. Every change
  is signed with your passkey (§8.4 Face ID). A machine's page opens its own people
  (`PeoplePage`), the same rows narrowed to it.

What Hub no longer shows, and where it is instead: a machine's address, round trip, CPU
load, CLI versions and account count (its page: the header, Connection, Provider CLIs,
Accounts); how far a machine's copy lags (the hub's page, with its "Why?"); your role on every
row (only "Member" is said, as it is what limits you); the You row (you are the first row of
People); machine and device counts in the header. The machines are a structure, not a
collection to sort, so they are not a `SortableTable` (§8.4). There is no who-can-do-what grid
and no "Add a device…" row at the foot of the machines.

On iPhone the page is the same, in one column, with "Everything is set up" at its top when
nothing needs you, and Skills and Providers are rows at its foot. Screenshots: `hub-mac.png`, `hub-iphone.png`, `hub-no-hub-iphone.png`,
`hub-person-mac.png`, `hub-needs-you-iphone.png` (`HubScreenshotTests`), `machines.png`,
`hub-page.png` (`MachinesScreenshotTests`), and the app's `mac-machines.png`,
`ios-machines.png`, `mac-person-sheet.png`, `ios-person-sheet.png` (`ScreenshotTests`).

The hub's page (`HubPage`) reads "Connected · backing up 2 hosts · last batch 3 min. ago".
Its owners get two tabs: **Overview** and **Secrets** (the sets, their grants and secrets, and the
recent access). Overview is a strip of quiet chips (sessions, with the per-state breakdown on
hover; idle; archived; size), then a hosts table: freshness, sessions and top projects.
Freshness (`Freshness`) is always relative on the hub's page: "✓ caught up" with the last
batch's age, or "6 h behind" with a "Why?" popover, when the host has been offline that long or
its last batch arrived that late (more than five minutes). The gear opens the hub's machine
page (connection, forget). Screenshots: `machines.png`, `hub-page.png` (HerderKit's
`MachinesScreenshotTests`).

A session a paired hub replicates is listed once (`Lists.shadowed`): from its own host while
that host is paired here and connected, else from the hub, read-only. Only the listed copy is
followed, so pairing a hub does not stream every session twice.

In `MachineSettingsSheet` an owner backs a connected machine up (`BackupField`): it shows
where the machine backs up (`get_hub_link`), backs it up to a connected hub this device owns
(`pair_hub_host` on the hub, then `link_hub` on the machine), or stops (`unlink_hub`,
then `revoke_hub_host` on the hub when it is paired here as its owner).

On a machine's page or Providers an owner adds an account (`AddAccountSheet`, §8.8);
**Log in on N machines** starts one login per machine in Activity (§4.9) and closes the sheet.
Each account opens its Account page (§8.6), where it is edited and signed in again.

Providers › **Update All**, a CLI's Install or Update, and **Install & Set Up** queue each job in
Activity with `Fleet.install`. The daemon checks the CLI's version again before it closes an
install's terminal, so the machine's versions are current when the job ends.

**Adding a device** (`AddDevice.swift`, P22.5). Two halves of one flow, sharing the
per-machine rows and their marks. A device with machines offers **Add a Device** in
Hub's header and on the You page's Devices (§8.9), once a machine knows it as a person
(`Fleet.canShare`). Its sheet (`AddDeviceSheet`, "Add a device") shows the `herder://fleet` link
of `Client::share()`, which names you and your passkeys as your connected machines list them, as
a large QR code (or why it could not make one), then **Shares your 5 machines** with each machine's name as a chip, and one line:
the code grants nothing by itself, it holds names and addresses, not keys, and each machine lets
in only a device with your passkey. The footer has the hint (on a Mac, copy the link and paste
it), **Copy Link** and **Done**.

The other device takes the link from the camera, the scanner, a paste or an opened link, and
`JoinFleetSheet` (`FleetJoin`) opens on a progress bar, **Scan · Sign in · Done**, and "Sign in
to your 5 machines". Under **As**, a card names the person the link is from (`FleetJoin.person`):
only their passkeys may sign (`allowCredentials`), so Face ID offers only those. Rows are machine **names**,
the address only in secondary monospace text. Every machine is reached first, before any Face
ID (`Fleet.reach` opens a sign-in connection and drops it): a green dot reads Ready, and one no
address answers says why at once, "Can't reach it: Tailscale may be off on this iPhone" for a
Tailscale address (100.64.0.0/10, fd7a:115c:a1e0::/48, `*.ts.net`) or "may be on another
network" otherwise, with its fix and **Try Again**. One button, **Sign In with Face ID**, signs
in to every machine reached; Face ID still asks once per machine, as each asks its own challenge,
and the hint says so ("mini-k8s can wait"). Afterwards the title reads "Signed in to 3 of 5" and
each row that needs you gives its cause and fix inline, with **Try Again** on the row: can't
reach it; or refused with the reason the machine gives (`SignInRefusal`): "Knows you by another
passkey: Tomas in 1Password" (pick that one; the place comes from the passkey's AAGUID,
`passkeyStore`), "Ask Tomas to add you" (it knows nobody by this passkey; it names its owners,
or says to run `herder claim` when it has none to name), or "Face ID was skipped, try again"
(the password manager signed without user verification, which machines require). Any other
refusal shows the machine's error under a red ✗; amber `!` marks only what has a known fix. **Done for Now** closes with what is left named in the hint; once nothing
is left the title reads "This iPhone is on all 5 machines" and the bar reaches Done. Marks:
✓ green on it, `!` amber needs you, ✗ red unexplained, a spinner while reached or signing in,
a green dot ready.
Closing Face ID stops; **Sign In** again signs in to what is left. A machine this device has
already shows "Already on this iPhone" and is never signed in again. A device with no machines
shows Welcome instead (§4.10). `AddDeviceScreenshotTests` draws Add a device, and the receiving
side before Face ID, with what is left, and done.

**Inviting a teammate** (`InviteSheet.swift`, P22.8). People's **Invite a teammate…** opens Invite a
Teammate: an optional name (it only labels the link), Member or Owner as a segmented control with
its meaning in one line under it ("Drives sessions. Never gets a terminal."), and the machines as
a checklist under **All my machines**, every machine you own and is connected ticked, or only the
one whose People page it was opened from. Each daemon mints its own one-time invite (`invite`),
so the link covers the machines ticked now; the caption says a machine added later needs its own
invite. **Create Invite Link** asks each machine in turn, one Face ID each, and folds their
invites into one `herder://invite` link (`InviteLink`): `by` (you), `for`, `role`, then each
machine's `host`s, `fp`, `invite` and `name`. The link screen shows the QR code, "Member on 5
machines", "Works once · expires in 9:41" (the earliest machine's expiry) and the link in short
monospace, with **Copy Link** and **Share…** in the footer. A machine that did not mint is listed
under it in amber.

**Joining from an invite** (`JoinInvite.swift`). An opened `herder://invite` link
(`AppLink.invite`) opens `JoinInviteSheet` on any launch, the first included, skipping the
new-or-existing choice: Tomas's avatar, "Tomas invited you to herder", "As a member on 5
machines.", **Your name** (prefilled from `for`), a note that herder creates a passkey of that
name in Apple Passwords, the machines, and **Create Passkey and Join**. The first machine that
answers makes the passkey from its offer and takes it (`accept_invite` with `register`); each
other machine takes the same person by that passkey (`existing`), one Face ID each. A device
that already knows you joins with your passkey instead (**Join with Face ID**), so you stay one
person. Rows end Member/Owner ✓, already on this device, can't reach it (on Tailscale?), the
invite was used or has expired (ask Tomas for a new link), or the machine's error; **Try
Again** retries what is left, and **Start Using herder** closes it. `InviteScreenshotTests`
draws the form, the link, and joining before and after.

**Adding a machine** (`AddMachine.swift`, flow 3 of the onboarding design). Fleet's header
action, and Welcome's "Add another machine", open **Add a machine**: one sheet that runs
Install · Approve · Done under a `FlowProgress` bar (numbered circles joined by lines on the
Mac, a bar per step on the iPhone). It replaces Add to Fleet's device / machine / hub chooser,
the Claim your machines sheet that came up on launch and Fleet's claim banner.

- **Install** has three tabs (`MachineSource`): **Linux or Mac** (`curl -fsSL
  https://herder.sh/install | sh` then `herder service install`), **Kubernetes** (the hub of
  `deploy/hub.yaml`, then `herder claim` in its pod) and **Has herder** (`herder claim`).
  Each command prints the machine's `herder://own` link and its QR code. The Mac watches the
  clipboard and goes on as soon as a herder link is copied; the link can be pasted into the
  field too, and the hint says machines on Tailscale need Tailscale on this Mac. The iPhone's
  footer is **Scan the Code** (the camera takes the sheet's place) and **Paste a Link**. Below,
  "Or a hub your machines use" lists the hubs your machines back up to that this device has
  not signed in to (`UnpairedHub`), each with **Sign In**: a hub is added the way a machine
  is. A `herder://login` or `herder://fleet` link hands over to its own sheet, in this one's place.
- **Approve** names the machine ("Make gpu-box yours"), with its address and short fingerprint in
  secondary monospace and the code its terminal shows to compare. **As** shows the passkey that
  approves: your name as your machines list you, and where your passkeys are kept, by their
  AAGUID (`PasskeyHome`: "Your passkey in Apple Passwords"). **Approve with Face ID** (or Touch
  ID) is the one forward button, blue; **Not Mine** goes back to Install. On a device with no
  machines, "New to herder? Create a passkey" asks a name and makes the passkey as it approves.
- **Done** reads "gpu-box is yours · You’re its owner." It lists your devices: this one signed
  in, your other Macs and iPhones not on it yet with **Add a Device** to bring it over, terminals
  not needed. When you own a connected hub and the machine backs up nowhere, **Back up to
  herder-hub-0** is on, and links the machine at once (`pair_hub_host`, then `link_hub`);
  turning it off sets the link's backup and secrets off. The footer is **Start a Session on It**
  and **Done**.

Claim your machines (`ClaimSheet`), which moves machines that still know you by an old
per-machine user to your passkey and asks about the users nobody can place, no longer comes up
on launch and has no Fleet banner: it opens from People (`fleet.offerClaim`), the entry Hub's
Needs you takes over. A `herder://own` link opened from outside the app, and a hub set up from
a machine's Backup, still approve in `ApproveSheet`. `AddMachineScreenshotTests` draws Install,
Kubernetes, Approve, Done and a hub to sign in to (`mac-add-machine-*.png`, `mac-add-hub.png`).

### 4.4.1 Remote access (`FleetReach`, `RemoteAccessPage`, P26.18, P27.8, P28.9)

How this fleet is reached from outside home, and how to set that up, in one calm place: the
one place to pick and set up each route ([remote-access.md](remote-access.md)). herder is
married to no vendor: every connection is end-to-end mutual TLS to the machine whatever carries
it ([public-access.md](public-access.md)). The page says what each route this device could use
is doing, from data it already has; sets up in a few taps the routes herder runs itself (an
imported WireGuard config, herder's WireGuard on the hub, a Cloudflare tunnel or relay the hub
runs); and gives short steps for the ones the owner runs. Nothing here is a problem to fix: a
route not set up is a choice, never amber, never in Needs you, never in the badge.

**Routes** (`FleetReach.routes`), each with a state (`FleetReach.State`): **working** (green
dot), **set up, not seen working from outside yet** (grey dashed ring), **set up, idle until
needed** (grey dot: an imported WireGuard config no connection needs now), **not set up** (grey
ring), and, only for an address that cannot work as typed, **won't work** (amber triangle).

| route | what it is read from | states |
|---|---|---|
| **Through the hub** | the hub's furthest-reaching address (`AddressScope.anywhere`, set once under Public addresses, P26.1), its front-door login (`Machine.addressHeaders` for that address, P26.2), and its check (`PublicCheck`, P26.3) | working while this device is connected through it, or once it was ("Worked from outside 2h ago"); won't work when the name resolves only to the LAN or to nothing; set up otherwise; not set up with no public address |
| **Tailscale** | every machine's addresses in Tailscale's ranges (100.64.0.0/10, fd7a:115c:a1e0::/48, `*.ts.net`), and whether its connection is over one now (`MachineRoute.tailscale`) | working while a machine answers on it, or once one did; set up when machines have Tailscale addresses but none answered on one yet; not set up with none |
| **Another VPN on this device** (a router's WireGuard or OpenVPN server, through an app here) | a machine connected at a private IPv4 address (`MachineRoute.local`) that is on none of this device's own networks, while this device has a tunnel interface of its own with an IPv4 address outside Tailscale's range (`NetworkInterface`) | working while that holds, or once it did, naming the home subnets that answered; otherwise not set up |

herder's own options (`RemoteOptions`), read from this device's WireGuard configs
(`Client::wireguard_tunnels`) and the hub's `get_remote_access`, asked when the hub connects and
after each change:

| option | states |
|---|---|
| **Your VPN, in herder** (an imported WireGuard config, P27.3) | working while a connection runs through one; idle once one is imported; not set up |
| **herder's WireGuard on the hub** (P27.4) | working while this device's connection runs through it; set up when the hub offers it and this device is enrolled; not set up when the hub has it off or this device is not enrolled |
| **Cloudflare, set up by the hub** (the managed tunnel, P27.6, and the Durable Object relay, P27.5) | each from its `RouteStatus`: up is working, setting up is unseen, failed is **won't work** with Cloudflare's message; the card takes the failed one first, else the better |

They join the Hub tab's row only once set up, so a fleet that uses none of them reads as before.

"Once it was" is this device's memory (`RemoteSightings`, in its defaults): when a route last
worked from outside, so at home the page still says the router's VPN worked yesterday, rather
than "not set up". Nothing is probed: the page reads only connections the app made anyway.

**Per hub.** Remote access is a hub's: its public address, its WireGuard, its Cloudflare tunnel
and relay. `Page.remoteAccess` carries the hub, and `FleetReach` and `RemoteAccessReader` take it.
Each hub's page (the hub's row in Hub and machines) has the same card on its Overview, for its
owners; with several hubs the page's title names it ("Remote access · draugelis-hub").
Imported WireGuard configs and Tailscale are this device's and show on every hub's page alike.

**On the Hub tab** (`RemoteAccessSection`): one card under **Remote access**, after Hub and
machines; with several hubs, one per hub, its name leading: a globe tile, green when any route works, then one line (`FleetReach.summary`) over
each route's mark and short name (● Hub ● Tailscale ○ Router VPN), and a chevron:

- "Reachable from anywhere through the hub" — the hub route works;
- "Reachable over Tailscale", "Reachable over your router's VPN", "Reachable over herder's
  WireGuard", "your VPN" or "the Cloudflare relay", those working joined ("A, B and C") — the hub
  route does not, another does;
- "The hub's public address hub.example.com doesn't reach it from outside" — won't work;
- "The hub has a public address, not seen working from outside yet" — set up, unseen;
- "Machines have Tailscale addresses, not seen answering on them yet";
- "Reached at home only · set up access from anywhere" — nothing set up.

**The page** (`RemoteAccessPage`, a `DetailPage`, `Page.remoteAccess`, P28.9): a calm summary,
then one tab per way in, then one quiet line: every connection is end-to-end encrypted to the
machine whatever carries it, and none of these is required.

**The summary**, a card: the globe tile, `FleetReach.summary` in a line, and under it every
machine's route in one more (`MachineRoutes.line`): "All 4 connected · Tailscale · 38 ms",
"3 of 4 connected · 3 routes · 12–61 ms" (route names while there are two or fewer), "No
machine connected right now". A tap opens it in place:

- the hub's **Public address** (`hub.example.com`, or "None, which is fine"), **Checked** (the
  `PublicCheck` sentence, or "Worked from outside 2h ago"), **Proxy headers** for a tunnel
  address ("Sends cf-access-client-id, cf-access-client-secret", or "None, which is fine": the
  inner mutual TLS already authenticates), **Relays to** (`FleetHost.relay`, §5.9), and **Open
  ‹hub›**, where public addresses and proxy headers are set;
- **each machine** (`MachineRoutesList`, from `MachineRoutes`): a green dot while connected, its
  name, and its route in use and round trip ("Tailscale · 38 ms", P26.15's `MachineRoute` and
  `Machine::quality`), "Offline", and "· pinned" or "· pinned to Home network". A tap opens its
  routes in place, in the order they are tried, numbered: each named by what carries it
  (`route_kind`: Local network, Your VPN, Tailscale, Internet, Hub WireGuard, Tunnel, Through
  ‹hub›, Cloudflare relay), its address in monospace, **In use** on the one in use, and a quiet
  menu: **In the race** (Auto), **Only this route** (pinned), **Never** (disabled, drawn dimmed),
  and Try Earlier / Try Later (`set_route`, `set_addresses`). Under them, one line: routes are
  tried when a connection starts, after a drop or a network change, never moved mid-use (P27.2).

**The tabs** (`RemoteTab`, `RemoteTabPicker`), a segmented control: **Your VPN**, **Hub
WireGuard**, **Cloudflare**, **Tailscale & others** (on iPhone, where four share the width: Your
VPN, Hub, Cloudflare, Others); where even those do not fit (a narrow phone at a large text
size), a menu of the same four. The page opens on the first tab whose way in works, else the first set up, else Your
VPN. Each tab holds one or more route cards (`RouteCard`): the route's tile, mark and state in
words, one line, its facts and actions, and **How to set it up** (`SetupSteps`): two or three
short numbered steps per option, commands in monospace, open while the route does not work yet
(Tailscale's and the port forward's start closed: nothing to set up in herder).

- **Your VPN** — *WireGuard configs* (`OwnVpnFacts`, P27.3): the line is "1 config · up now",
  "2 configs · idle until herder needs one", or what importing one does. A row per imported
  config: its mark (green while a connection runs through it, a grey dot while idle by
  design, never a dashed "not seen yet" ring), its name, and its status, saying why when unused:
  "Working · carries work-mbp" or "Working · up now"; "Not used: work-mbp is connected through
  Tailscale" (connections stay on the route in use, so the config is never tried while that
  route works), with **Try It Now**, which puts the machine's address through the config first
  and reconnects it (`Fleet.connect(_:through:)`); "Not used: no machine has a home address
  inside it"; "Idle · last used 2h ago" (this device's memory, `RemoteSightings` key `wg:<id>`)
  or "Idle · comes up when herder needs it". Under it the endpoint and what it routes, in
  monospace, truncated in the middle: its AllowedIPs, or "all addresses" for a router's
  full-tunnel export (`0.0.0.0/0`), never as the headline. Then **Remove**. client-core does not
  report a WireGuard handshake time, so none is shown. Then **Import a WireGuard Config…**: a name and
  a config field (paste), **Choose File…** for a `.conf`, on iPhone **Scan QR Code…**, and
  **Import** (`import_wireguard`), in one row where it fits, else the sources over Cancel and
  Import, else one per line, so the form fits a 320-point iPhone at large text; one line says the private key stays on this device and only
  herder's connections use it, so another VPN here stays on. Steps: add a client on your
  WireGuard server (a UniFi gateway: Settings › VPN › VPN Server), import it here, and that's
  all: the machines' home addresses (`FleetReach.homeSubnets`) answer through it.
- **Hub WireGuard** — *herder's WireGuard on the hub* (`HubWireGuardFacts`, P27.4): while the
  hub offers it, **Use on this device**, a switch (`set_hub_wireguard`). To an owner, the
  router's public `host:port` and the hub's UDP port (51900 by default) and **Turn On**; once on,
  **Change…** and **Turn Off** (`set_remote_access`). Steps: an owner turns it on, forward that
  UDP port to the hub (a hub in Kubernetes has it on its Service), turn it on per device.
- **Cloudflare** — *Relay and tunnel, set up by the hub* (`CloudflareFacts`, P27.5, P27.6): a row
  each for the **Tunnel** and the **Relay** while set up, with its mark and host or Cloudflare's
  message. To an owner, **Set Up…** opens the account ID, the API token (secure; kept on the hub
  as the secret `cloudflare/CLOUDFLARE_API_TOKEN`, where `herder hub tunnel` puts it too, never
  read back; left empty it keeps the one there), the tunnel's hostname (optional) and a
  **Relay** switch, and **Set Up** (`put_secret`, then `set_remote_access`); once set up,
  **Change…** and **Remove**. Steps: the token's scopes, Set Up, and, as a second option, a
  Cloudflare Tunnel run by hand (`cloudflared`, then its address under Public addresses).
  *Browser sign-in* (`FrontDoorFacts`, P28.7): working while this device is signed in to the
  login in front of the hub's tunnel, set up while it asks; **Sign In…** or **Sign In Again…**
  opens the login in a browser sheet that closes once the hub has the token (as on the
  machine's page, §8.7). Steps: a Cloudflare Access self-hosted application with an Allow
  policy.
- **Tailscale & others** — one line: these carry herder by themselves once they reach your
  machines. *Tailscale*: a row per machine with a Tailscale address ("Answers on it now",
  "Answered 3d ago", "Has a Tailscale address"). *Another VPN on this device* (the router's VPN
  as `FleetReach.router` detects it): **Home subnets** that answered, when it last worked; "None
  seen yet" otherwise, no steps. *Port forward or proxy*: the hub's public address when it is not
  a tunnel's (`FleetReach.directState`), with Port forward and Reverse proxy steps.

The tabs for what the hub runs say "Needs a hub" with no hub, with one step to add one. A
member sees each option's state and "An owner of the hub sets it up". A hub too old to answer
says "The hub's herder is too old for this. Update it from Hub › Updates." in the card's line.
Nothing is amber unless set up so it cannot work. The TUI's remote access screen (`w` in the
fleet, `docs/tui-design.md` §2.6) sets up the same options, and ranks routes with `o`; browser
sign-in to a front door is `s` on a tunnel route there.

Screenshots (`RemoteAccessScreenshotTests`): `remote-access-hub-iphone.png` (the Hub tab's
row, all well); `remote-access-<tab>-mac.png` and `remote-access-<tab>-iphone.png` for each tab
(`your-vpn`, `hub-wireguard`, `cloudflare`, `others`) with all set up: a WireGuard config
imported and up, the hub's WireGuard on, its Cloudflare tunnel up and relay failed, signed in
to its front door, Tailscale on two machines, the router's VPN seen yesterday;
`remote-access-summary-mac.png` and `-iphone.png` (the summary opened: the hub's public address
and each machine's route, work-mbp pinned through the hub); `remote-access-none-iphone.png`
(nothing set up, no hub); `remote-access-offers-hub-wireguard-iphone.png` and
`remote-access-offers-cloudflare-iphone.png` (a hub this device owns, nothing of herder's set
up: each offered); `remote-access-your-vpn-se.png` and `remote-access-import-se.png` (320 points
at accessibility text size: a UniFi config with a long name and endpoint, unused while
trash-can-01 stays on Tailscale, and the import form with a long config pasted; the test also
checks each fits in 320 points). The Hub tab's row also shows in `hub-mac.png` and `hub-iphone.png`.

### 4.4.2 Providers (`ProvidersView`, `ProvidersPage`, P26.26)

Providers reads at a glance: **Needs you** first (signed-out accounts, failed installs, each
with its fix), then **Accounts**, then **CLI versions**, herder's versions, MCP servers and the
week's models.

Accounts are grouped by provider (its mark, name and count), and within a provider by where
they live: **Hub logins · home-hub** (the hub's logins, shared by every host it serves, and the
hub's proxy) above **Machine logins** (each machine's own). A provider with no hub logins shows
its rows under its name alone. Each row is one login (`ProviderAccounts.Login`), never one per
machine: accounts signed in as one email are one row, whatever case a machine spells it in,
and a machine that has not probed its email yet joins it by the email-shaped label it was added
under (`ProviderAccounts.identity`). The row lists the login's machines by name.

- **Identity**: the email is the row's title, the display label beside it in tertiary when it
  says more, so two logins whose labels look alike ("Sam Secutity", "sam.security@…") read
  apart by email, or the same. A login without an email shows its label. The hub's proxy (an
  endpoint account on the hub's key) is **Hub proxy**: never its URL, never the label it was
  added under; its URL is on its Account page only. Another endpoint account shows its label and
  an Endpoint badge. Fallback logins carry a Fallback badge. The word "Vault" is never shown.
- **Columns** (wide): Account, Machines, Session left, Week left, 7 d cost, under one quiet
  header; narrow (iPhone, a narrow pane): the login, its label and machines under it, and its
  session window. A limit not reported is a blank cell, not "No limits reported"; a login
  signed out everywhere says Signed out.
- **Rename and remove from the list**: the row's context menu (Mac, and a long press on
  iPhone) has Open, Rename… and Remove…; on iPhone a trailing swipe has Remove and Rename. The
  rules are #734's: only an owner sees them. A machine's login is renamed on every connected
  machine the user owns, and removed from one machine at a time: the confirmation asks which
  when it is on several, and says the login stays in its config directory. One of the hub's
  logins is renamed and removed in place, on the hub, as its Logins tab does (`LoginChanges`,
  `HubLogins.remove(named:)`), for the hub's owners only. The hub's proxy is removed like a
  machine's login, and has no label to rename. A refusal shows above the page.
- **Not on every machine** is one quiet line under the accounts, "3 accounts aren't on every
  machine · Set Up…", the machines on hover; Set Up… opens `SetUpSheet`.

On iPhone the page is a `List`, so each account row swipes; on the Mac it stacks in a scroll
view. Screenshots: `providers-tidy-mac.png`, `providers-tidy-iphone.png` (the fleet the todo
describes, `ProvidersTidyScreenshotTests`), `providers.png`, `providers-380.png`.

### 4.5 Usage (`UsageView`)

Modelled on T3 Code's Usage page. A period picker (24h, 7d, 30d, month to date) and a machine
filter, all machines added up by default (`UsageReport`, from each connected machine's
`get_usage_summary`; a hub is not asked). Then the totals as tiles: API-equivalent cost
("≈" and "partly estimated" when herder priced some of it), tokens, cache savings (the share of
input read from the prompt cache), input, output, cache read and write. Then one card per
account, costliest first: provider, tokens and dollars for the period, and what is left of its
plan's session and weekly windows with their reset (`UsageBar`, the windows Fleet shows).
Last, a by-model table of turns, tokens and dollars. It fills the width on the Mac, like
Fleet; on iPhone it is the Usage tab. Screenshots are still to come, in `docs/screenshots/p11-4`.

### 4.6 Skills (`SkillsView`)

Mockups §8. The header says how the library stands ("14 in library · synced from git · 1 machine
behind", `SkillLibrary.status`), with **Pull** once there is a repository, and **Import** and
**New Skill** (primary) for an owner (`SkillActions`; on iPhone, in the toolbar). Under it, three
tabs with their counts, each with an ⓘ that says where its skills come from:

- **Library** (`SkillLibrary`, from each machine's `skills_status`): a `SortableTable` with the
  skill and its description, the providers it reaches, one column per machine (a hub keeps no
  library) and the skill's menu (Edit, Delete). A machine's cell is the skill's switch there
  (`set_skill_enabled`); where the machine does not have the skill, an amber dot if the machine
  is behind, else a dash. Under the table, one line of sync health: the repository, then who is
  behind, cannot pull or is on another repository, with **Pull now**, else the commit every
  machine is at; a failed pull's error follows on its own line. A machine is behind when it is
  not at the commit most connected machines are at (`SkillLibrary.head`, the one pulled last
  between equals); the protocol has no commit counts. Without a repository, the line says the
  library is kept on each machine, with a git URL field and **Sync** (`set_skills_repo`, through
  one machine the user owns; the client sets it on the rest, and each pushes the skills it has)
  and the explanation in its ⓘ. A write then goes to every connected machine the user owns;
  with a repository it goes through one machine and the others pull.
- **Account**: the skills in each account's own folder (`~/.claude/skills`, with those Claude
  syncs from claude.ai), read-only, with the account and machine.
- **Project**: the skills checked in to a project's repository, read-only with their folder:
  the project of the session open beside the screen, or one picked from the menu above.

An empty tab says what it would list and where that comes from. **New Skill** and **Edit** open
`SkillEditorSheet` (name, description, instructions; editing replaces the skill's folder, since
the app cannot read a skill's files); **Import** opens `SkillImportSheet`: a folder picked on the
device, every file in it but the hidden ones, named after it (`SkillFolder`), or a git URL and a
folder in it. Both are `AppSheet`s; a refused change shows as a toast. Members see everything and
change nothing: the actions and menus are hidden, the switches disabled, and a line says why. It
fills the width on the Mac; on iPhone it opens from the foot of Hub. Screenshots:
`mac-skills.png`, `ios-skills.png` (`apple/ScreenshotTests`, against the demo fleet's library).

### 4.7 List rules (every session list)

- **Task lists:** the Board (§4.8), a project's list and Chats (§4.2) list top-level task
  trees, one `TaskListRow` each, sectioned a day each by the sort menu; a child has no row of its
  own, its parent's says "N agents" and it opens from the session (§5.6).
- **Archiving hides a session, never its live children:** each tree is built from all of a
  project's sessions before the list splits them. A tree with any session that is not archived
  is listed with the live ones, without its archived sessions, except an archived parent, which
  stays, dimmed, to lead its live children. A parent's child count counts all its children.
- **Archived last and collapsed:** a project's and Chats' archived tasks go in **Archived · N**
  at the end, collapsed; opening it shows them, dimmed, each archived child no live session
  hangs from as a tree of its own. Archived sessions with no project are not listed.
- **One task row:** `TaskListRow` in every task list: the state glyph, the title, a context
  (the Board's project, a project's machine and branch) · activity · "▸ N agents" line, and the
  age. A row opens its session into the selection on Mac and iPad, or pushes it on iPhone.
  `SessionRow` remains for the iPhone's Projects search results.
- **Created order by default, on every device:** a task list's sort starts at Created
  (`BoardSort.standard`), newest created first, on the Mac, iPad and iPhone alike, so a task
  keeps its place while its sessions work instead of jumping to the top with each turn; a sort
  the user picked stays, per device. The lists without a sort menu, Bots and the archived tasks,
  and the tasks within a Project section, are in created order too (`BoardSection.created`).
- **Search:** the pane's search field filters by title, branch, worktree, project, machine and
  PR number or title (`SessionSummary.matches`).

### 4.8 Board (`BoardView`, `Lists.board`)

A task list you clear by archiving. On iPhone, a connection line ("1 machine connected",
`ConnectionLine`) heads it; on the Mac and iPad the page header's status says "9 open · 3 working",
with the machines after it while one is not connected. With no machine paired it offers Add
Machine.

- **One list of top-level task trees,** sectioned by the day their top session was created
  (Today, Yesterday, then the date), newest first (`BoardSection`). The sort menu
  (`BoardSortMenu`, kept in `boardSort`) offers Created, by the top session's ULID, the default
  (§4.7); Recent, by the day of last activity (Earlier for a tree whose events have not loaded);
  and Project, a section a project, each newest created first. A child never
  is a task of its own: "▸ N agents" on its task's line unfolds its herder children and provider
  agents under the row, each with the tree line, its provider's mark, its title and its own
  state glyph; tapping one opens it (a provider agent as its page). Which tasks are unfolded is
  kept on the device (`UnfoldedTasks`).
- **Row** (`TaskListRow`, shared with §4.2): one leading glyph, the state; the title over the
  full width, two lines at most; under it `project ·` what the task is doing `· ▸ N agents`; the
  trailing column holds only the age of its last activity, which on the Mac gives way to the
  check that archives the task while the row is hovered or the keyboard's. The line truncates before the title does.
- **Three states** (`TaskState`), read from the tree's sessions only, never from a PR, CI or a
  review: working ◐ (`Theme.running`) while one runs or waits for capacity; waiting for you, a
  small amber dot, while one waits on an approval or a question or stopped on a failed turn, the
  line then saying what it waits for; idle ○ otherwise. There are no request cards on the Board:
  approvals and questions are answered in the session (§5.3); the sidebar's Board badge counts
  them.
- **Archiving completes a task:** the check on the Mac, E on the Mac, a swipe on iOS, or the context menu
  archives the top session, and with it the tree (the daemon archives children first). The row
  goes at once; the toast's Undo stays 5 s, and ⌘Z (the window's undo manager) undoes too.
  "Archived today · N" ends the list, with Show Archived listing the tasks archived today,
  newest created first, dimmed, their circle filled: it or a swipe brings one back.
- **Mac keyboard:** J and K move the highlighted row, Return opens it beside the list, E
  archives it; a legend under the list says so.
- **Search** keeps a tree when its top or any of its children matches.

### 4.9 Activity (`Activity`, `ActivityChip`, `ActivityPanel`)

One place for everything long-running this device started: CLI installs and updates, account
logins and Log In Again, AWS SSO sign-ins (`AwsSignInSheet` only picks the profile and machines,
then hands each machine's sign-in to Activity). Starting one never opens a sheet. Jobs live
while the app runs (`Fleet.activity`), each in its own terminal on its machine, and run whether
their terminal is on screen or not.

- **Indicator.** On the Mac and iPad, `Pane` puts `ActivityChip` in the `PageHeader`, between
  the status and the actions: "Activity · N" (N jobs not ended) with a ring of the jobs done,
  amber while one needs the user; a ✓ (or a red ! after a failure) once all have ended. Hidden
  with no jobs. On the iPhone, `ActivityToolbarButton` in each tab's toolbar opens the same
  list as a sheet (`AppSheet.activity`).
- **List** (`ActivityList`): grouped as Needs you (a login waiting for its browser login, an AWS
  code to approve), Running, Queued and Done (newest first). Each row: a title that says the
  outcome once ended ("Update Codex on work-mbp", "Updated Claude on work-mbp", "OpenCode on
  trash-can-01 failed"), a detail line (the versions, the step, or why it failed) and its
  action: **Open login**, **Approve**, or **Retry**. **Clear finished** clears Done.
- **Detail** (`ActivityDetail`): the outcome chip, the warnings read out of the vendor's output
  (`VendorWarning`: a second, npm-installed Claude, with the command that removes it to copy),
  Cancel Login or Retry, the terminal and **Copy log** (`TerminalConnection.log`, the output
  without its escape sequences).
- **Queue** (`Activity.startable`): installs on the same machine run one at a time, as two
  package managers writing one prefix trip over each other; different machines run at once.
  Logins and sign-ins start at once: they wait on the user and would hold the queue.

Screenshots: [`screenshots/p14-6/activity.png`](screenshots/p14-6/activity.png)
(`ActivityScreenshotTests`); `mac-activity-queued.png`, `mac-activity-done.png`,
`mac-activity-detail.png`, `mac-activity-login.png`, `ios-activity-login.png` from
ScreenshotTests.

### 4.10 Welcome, the first launch (`WelcomeView`, P22.4)

A device with no machines shows Welcome full screen, in place of the tabs or the sidebar
(`FleetView` holds a `WelcomeFlow` while it is on). It asks one question and nothing else:

- **I’m new to herder**: three steps, under a progress bar (`WelcomeProgress`: You · Machine ·
  Approve), each with one forward button.
- **I already use herder**: Add a machine, which takes the other device's link, the camera on
  iPhone (§4.4), so
  a returning person signs in with the passkey they have and never becomes a second person.
- **Explore a demo**, quietly under the two. A teammate's invite line ("Got an invite from a
  teammate? Open it") shows once the app can open `herder://invite` links; `WelcomeView(invite:)`
  takes it.

The new path:

1. **You.** "What should we call you?" The name is asked once, here: it becomes the person on
   the machine and the label of the passkey, so a picker later shows the name, not "Owner".
   The passkey is made at Approve. "Already have a herder passkey? Use it instead" goes to the
   existing path.
2. **Machine.** "Install herder on a machine": the command to run, ready to copy, and where
   herder runs as rows: Linux or Mac (the install script and `herder service install`),
   Kubernetes or Docker (`herder claim` in the container), It already runs herder (`herder
   claim`). The iPhone scans the QR code it prints (**Scan the Code**, or **Paste a Link
   Instead**); the Mac pastes the `herder://own` link (**Paste the Link**). A terminal's
   `herder://login` link is refused with why; another device's `herder://fleet` code signs in
   to its machines instead (`JoinFleetSheet`). There is no "This Mac" choice: the app cannot
   install the daemon on the Mac it runs on yet.
3. **Approve.** "Make trash-can-01 yours": the machine by name with its address in monospace,
   the code its terminal shows, small, to compare; "You’ll sign in as" and the passkey card,
   the name and "New passkey · saved in Apple Passwords or your password manager". **Create
   Passkey and Approve** makes the passkey and claims the machine as a new person of that name
   (`Fleet.approve(_:with:newPasskey:)`, as `ApproveSheet`'s new-passkey path): one Face ID or
   Touch ID. Closing the prompt stays to try again; a refusal shows the machine's reason.
4. **Done.** "trash-can-01 is yours", where the passkey is kept, then one forward button,
   **Start a Session** (New Session), with Add another machine, Use herder on your Mac/iPhone
   (Add a device) and Invite a teammate as rows.

On the iPhone, Back is a chevron at the top and the buttons dock at the bottom: the forward one
a 52 pt `Theme.action` capsule. On the Mac the step sits in a 520 pt column with Back bottom
left and the forward button, filled `Theme.action`, bottom right. A machine added another way
(an opened link, another device's code) ends Welcome, unless the new path is approving or done;
forgetting the last machine brings it back. `WelcomeScreenshotTests` draws every step on the Mac
and an iPhone (`welcome-<step>-<mac|iphone>.png`).

### 4.11 Integrations (`Integrations.swift`)

For anyone who owns a machine (`Fleet.showsIntegrations`), demo or not: an **Integrations** row
under Workspace after Hub (Mac sidebar, rail and switcher), and a link at the foot of Hub on
iPhone. One calm page, two sections, no filters:

- **Installed**: the fleet's Slack and Telegram bots (`InstalledBot`, from `FleetBots`), a row
  each with its logo tile, name, kind, machine and people, and its connection's `StatusChip`. A
  row opens the bot's page (`BotPage`): its people, instructions and memory, what new threads
  run on, its channels, Remove. A bot the sidebar lists that this device can't manage (its
  machine offline, a member's, behind a hub, gone) has a row that says why and opens nothing; a
  machine that can't list its bots has a `BotsNote` line under them.
- **Available**: the catalog (`Integration.catalog`) as cards: logo tile, name, one line of what
  it does. Slack and Telegram have **Install**, which opens Add Bot (`AppSheet.addBot`) on that
  kind; every other entry says a quiet *Coming soon* and has no action.

The Mac pane's status line is `FleetBots.status`. Logos are in
`Resources/IntegrationLogos` (sources and licences in its NOTICE.md). Screenshots:
`integrations-*.png` (`IntegrationsScreenshotTests`), `ios-integrations*.png`
(`IntegrationsUITests`), `mac-integrations.png`, `ios-integrations.png` (`ScreenshotTests`).

---

## 5. Session (`SessionView`)

### 5.1 Header

From the top: a child's `ChildBanner` ("Agent of ‹parent›", Back), then the header. Both sit
in the session's column (`SessionColumn`, P16.4): their left edge on the transcript's, their
right edge on the composer's, at every width; in a narrow pane the transcript keeps
`Theme.paneMargin`. The header is at least `Theme.headerHeight`, its title on the line of the
list pane's title and the sidebar's top bar.

- **Left, stacked:** the title (`Theme.page`, as a `PageHeader`'s, two lines at most), the
  status line (`StatusGlyph` + state label + `· project · machine`, in `Theme.body`; while
  the machine's signal is not good, its mark and word after its name, and a tap opens its
  connection card, §5.9), the
  branch (monospace, one line, middle-truncated), and "Forked from …" when it is a fork. While
  the session's account is signed out, the amber "Needs sign-in" chip takes the state label's
  place on the status line; its Board row shows the waiting dot and "Claude account needs
  sign-in".
- **Right, one row of 32 pt buttons, each with a tooltip:** the PRs chip (when linked), then
  `HeaderButton`s: Terminal / Chat (owners only, ⌘\`), Find (⌘F), Inspector (ⓘ, ⌥⌘I), list
  toggle (Mac, ⌘\), and the ⋯ menu (Interrupt, Rename…, Archive). They are quiet: an icon in
  `Theme.secondary`, `Theme.raised` on hover and while their mode is on, all icons with
  tooltips, centred on the title's first line (`VerticalAlignment.titleLine`).
- **The PRs chip rolls up the session's tree** (`PRRollup`): its own PRs and every
  descendant's (children, grandchildren), a PR linked to two of them counted once. It is one
  button, never one per PR (a labelled `HeaderButton`): a single PR shows its number ("#181"), more show how many
  are open ("3 open"), or how many there are once none is ("16 PRs"); the tooltip has the
  whole count. It is a header control like the rest, borderless, its text tinted by `Urgency`:
  failing while an open one fails its checks, conflicts or has changes requested, running
  while any is open, done once one merged, else quiet. It opens the tree's PRs (`PRList`): a
  popover on the Mac and iPad, a sheet on a phone, grouped by session (a descendant's heading
  opens it), Open / All once both differ, a search past ten, merged and closed folded. A PR
  opens in the browser; its context menu copies its link or unlinks it; Link PR… links one.
- **On a phone** the navigation bar holds Back, the PRs chip (icon and count) and the ⋯ menu,
  which also has Terminal, Find and the inspector. The title, status line and branch sit under
  it at the full 375 pt: the title wraps to two lines, the status line and branch truncate
  rather than wrap; a child's left edge carries a 3 pt `Theme.child` bar.

### 5.2 Transcript

- The content column is at most 760 pt, centred, with 16 pt margins (`SessionView`'s
  `LazyVStack`), so it reads the same on a 27" display and fits a phone with no horizontal
  scroll. Nothing inside may force a width: code blocks and tables scroll horizontally inside
  their own box (`MarkdownText`, `MarkdownTable`, cells capped at 320 pt).
- User messages are right-aligned bubbles (`Theme.bubble`, 18 pt corners) with 48 pt of space
  on the left. Assistant text is unframed markdown. Tool calls group into one quiet card of
  one-line rows (`ToolGroup`, `ToolRow`), reasoning is one italic line, notices are rules across
  the column (`NoticeLine`), as the TUI renders them.
- The transcript follows new output from the bottom; scrolled up, it stays put and returns to
  where it was left (`TranscriptScroll`, `FollowsGrowth`).

Assistant passages use native text selection (`TranscriptText`). **Comment** appears after
mouse-up, below the selection's last line, in a SwiftUI overlay outside the text's clipping.
On Mac, **Session → Comment on Selection** (⇧⌘M) also opens the field; on iPhone, use the
selection menu. Pending passages have an underline so find and inline-code backgrounds
remain visible. Comments are removable composer chips, saved with the session's draft and
cleared on send. Quotes omit attachment placeholders, trim line endings, escape leading
quote markers, and preserve code in a fenced block. A blank line separates quote and comment.
Linux assistant labels offer **Comment on Selection** in their context menu, open a comment
field, and insert the same quoted prompt format before the existing composer text. Linux
has no pending comment chips or passage highlights: it inserts editable text directly into
the composer. The action is disabled while the bottom area shows a question or another panel.

### 5.2.1 Turn failures (`FailureCard`, P14.8)

A failed turn is one card with its fix, not a line per attempt. The card that stands sits at
the end of the transcript; the same failure again (same class, same summary) with no turn
completed between folds into it with "×N". Its actions are buttons in a row (`PillButton`):

- **Auth** (amber): "‹Provider› signed out the ‹account› account on ‹machine›", how many
  messages are held, then **Sign in again** (owners only; starts the login as an Activity job
  and reads "Signing in… see Activity" while it runs), **Continue on ‹account› account** when the
  provider has another logged-in account with room (the reactive-failover rule: an offer, never
  automatic), and **Details** (the raw message). While the account needs sign-in, the session's
  queue shows in the transcript as dimmed bubbles marked "held" (not in the `QueueTray`), and the
  composer says "Messages you send now wait with the others". Once the account works again, the
  card becomes the quiet line "Signed in again · resumed".
- **Usage limit** (amber): the reset time, **Wait** (the machine runs the turn again at the reset;
  the card gives way to a line saying so), **Continue on ‹account› account** (switches and sends
  the failed prompt there), Details. Without a retry waiting, **Retry** instead of Wait.
- **Transient and fatal** (vermilion): the error's first sentence, **Retry** (sends the failed
  prompt again) and **Details**.

A failure is over once a turn completes, the session switches account or provider, or another
failure follows; it then reads as a `NoticeLine`.

### 5.3 Requests

The oldest approval, else the oldest question, pins above the composer as a `RequestCard`
("+N more" when there are others), with large Deny / Allow or numbered choices (48 pt), as the
TUI pins its request panel. It never replaces the composer: a question can also be answered by
typing.

In the transcript, each question is a `QuestionRecord` card where it was asked: its text,
rendered as Markdown, with "Waiting for you" (accent border) until it is answered. After that,
the card lists the choices with what each means and checks the one picked, or shows the typed
answer. An approval stays a line across the transcript.

### 5.4 Composer and its toolbar (`ComposerBox`)

- A rounded box (22 pt corners, `Theme.surface`): the prompt on top (2–12 lines on iOS;
  `PromptEditor` on the Mac), then inside its bottom edge the model menu (`ModelPicker`), the
  permission menu, dictation, attach (Mac; paste and drop everywhere) and the send button, which
  turns into stop while a turn runs with an empty prompt (`CircleButton`).
- Under it, a footer bar (`FooterMenu`): machine, account, branch. A child session tints the box
  edge with `Theme.child`.
- The column is the transcript's plus 24 pt (784 pt), centred, 12 pt from the window edges.
- **Focus:** on the Mac the prompt is focused when a session opens. On iPhone it is not: the
  session opens on its transcript, and the keyboard appears when the user taps the prompt.
  Dragging the transcript dismisses the keyboard.
- Read-only sessions (moved, or on an offline host) show a lock line in its place.
- **Skill mentions:** `$` starting the prompt's last word opens a picker (`SkillPicker`) at the
  top of the box with the session's skills (`session_skills`; a draft offers the machine's enabled
  library skills and its account's own), names starting with what follows the `$` first, each
  with its description and Library, Project or Account. A bare `$` with no skills to pick says
  so, pointing to Skills. A click or Return picks one; it goes in as `$name `, the text the agent
  gets, which the adapters rewrite per provider. A mention shows as a chip with its description:
  inline on the Mac (`PromptEditor`, as images and pastes), and above the text on iOS
  (`SkillStrip`), whose text view keeps the mention as typed.

### 5.5 Queue (`QueueTray`)

Queued messages stack above the composer in run order, four rows visible (34 pt rows on the
Mac, 44 pt on iOS), each with send now, remove, and drag to reorder; swipe to remove on iOS.

### 5.6 Children

`ChildrenCard` in the transcript lists a parent's children with their state; tapping one opens
it (pushed on iPhone, in place on Mac/iPad). `ChildReportCard` shows a child's report back.

### 5.7 Terminal (`TerminalPane`)

Owners only, as in the TUI. Terminal replaces the transcript and composer inside the session
view, on every size class, with its shell tabs on top; Chat switches back. On iOS a key bar
(esc, ctrl, arrows) sits above the keyboard.

### 5.8 New session (`ProjectPicker`, `DraftSessionView`)

New Session opens the project picker: search, one row per project, then "Other repository…".
Picking one opens the draft, an empty chat with the composer preselected for that project's
machine, model and permission mode; the first message creates the session and the draft becomes
it. The draft shows in the session pane on Mac/iPad and full screen on iPhone.

Screenshots: `mac-session.png`, `mac-session-approval.png`, `mac-session-running.png`,
`mac-session-terminal.png`, `ios-session.png`, `ios-session-keyboard.png`,
`ios-session-approval.png`, `ios-session-running.png`, `ios-session-menu.png`.

### 5.9 Connection and delivery (`ConnectionCard`, P26.15)

The user checks in for a few minutes at a time, often on a slow network, and needs to know two
things without reading a dashboard: can I reach this machine, and did my message get there.
The rule is **quiet when all is well, a word when it is not, everything one tap away**.

**Signal** (`ConnectionSignal`, from the machine's state and its round trips): **good**,
**slow** (connected, 300 ms or more on average on this connection, when sending and streaming
lag), **connecting**, **offline**. Only the last three are ever shown unasked, each as a small
mark plus one word (`SignalLabel`): a dashed ring "Connecting…", a grey ring "Offline" (never
red: a laptop asleep is expected), an amber tortoise "Slow".

**Route** (`MachineRoute`, from `Machine::address`): what the connection in use goes over,
named by kind, then its transport: **Local network** (a private range, loopback, `.local`),
**Tailscale** (100.64.0.0/10, fd7a:115c:a1e0::/48, `*.ts.net`), **Tunnel** (a `wss://`
address), **Internet** (any other public address), **Through ‹hub›** (a `hub://` route,
relayed by the hub), **Your VPN** (a `wg://` route through a WireGuard config imported into
herder), **Hub WireGuard** (`wg://hub/…`, herder's WireGuard on the hub) or **Cloudflare relay**
(`relay+wss://`), as `route_kind` names them (P27.1). The transport follows after a dot, "Tailscale · WebSocket"; every
connection is WebSocket today, and QUIC (P26.9) adds its own word there, not a new place.

Where it shows:

- **Session header** (§5.1): the status line ends `· project · machine`. While the machine's
  signal is not good, its mark and word follow ("devbox ◌ Connecting…", "devbox ○ Offline",
  "devbox 🐢 Slow"); while it is good, nothing. The status line is a button: one tap opens the
  machine's **connection card**, a popover on the Mac and iPad, a medium sheet on a phone.
- **Catching up** (`CatchingUpMark`, P26.35): back after a drop, a session the machine lists
  events of that this device has yet to get (`SessionModel.catchingUp(to:)`: loaded, its last
  seq behind the listed head) ends its status line with a mini spinner and "Catching up…" in
  `Theme.secondary`, so the messages it missed arriving one by one read as a catch-up, not as
  news. A task row (and a `SessionRow`) still catching up has the mini spinner alone, by its
  age. Nothing else: no banner, no count. It shows once the session has been behind for a
  second (`CatchingUpMark.delay`), so the moment between the machine listing a new event and
  the event itself arriving never flickers, and goes the moment the session is current. Not
  while the transcript says "Loading earlier messages" (P26.14), which already says it, nor for
  a session not loaded yet, whose row shows what its machine lists.
- **A sent message** (`DeliveryLine`, under its bubble, which stays dimmed until the session
  takes it): nothing for the first second, as almost every message is delivered by then; then
  "Sending…" with a small spinner; **✓ Delivered** once the machine has it and until the
  session takes it; "Waiting for devbox: offline · sends when it is back" (or "connecting")
  while its machine is not connected; after 15 s (`Outgoing.overdue`, #654) "Not delivered yet"
  with the reason, in the failure colour; "Not sent: ‹reason›" with **Retry** when the machine
  refused it. Tapping the line opens the same connection card.
- **Hub's machine rows** (§4.4): a connected machine's word is its route's kind ("Tailscale",
  "Local network", "Tunnel", "Through herder-hub"), where it said "Direct".
- **Machine page** (§8.7): the Connection section opens with the card, always shown, above
  the addresses and the link's history.
- **The sidebar's and Board's foot** stay as P26.7 left them: only open work waiting on an
  offline machine is said there (`StalledWork`).

**The connection card** (`ConnectionCard`, from `ConnectionFacts`): the machine's name with its
mark and state, then label–value rows, each only when it has a value:

| row | example |
|---|---|
| Route | Tailscale · WebSocket |
| Address | devbox.tail1234.ts.net:7447 (monospace) |
| Round trip | 38 ms · 41 ms on average, then the verdict's advice when it is not good |
| Connected for / Last connected | 12 min / 3 min ago (from the connection log) |
| Reconnects | 2 since the app opened |
| Messages | 1 sending · 2 delivered, not started (this device's outbox for the machine) |
| Why | the last error, while offline (`ConnectionState.explain`) |

and, at its foot, **Machine Page**, where the addresses are. Screenshots (`ConnectionScreenshotTests`):
`connection-header-mac.png` (all well: nothing extra), `connection-offline-mac.png` and
`connection-offline-iphone.png` (an offline machine in the header and on a message),
`connection-card-mac.png`, `connection-card-iphone.png`, and `connection-delivery-mac.png`
(each delivery line).

---

## 6. Secondary panes, sheets and popovers

| pane | Mac / iPad regular | iPhone / compact | component |
|---|---|---|---|
| Inspector (events, stats) | 300 pt side pane right of the chat, toggled from the header | sheet, medium and large detents | `SessionInspector` |
| Terminal | replaces the transcript | replaces the transcript | `TerminalPane` |
| Model, account, machine | popover (340 pt) | popover (fits 375 pt) | `ModelPicker`, `FooterMenu` |
| Permission mode, ⋯ | menu | menu | SwiftUI `Menu` |
| New Session | sheet | sheet, full width | `ProjectPicker` |
| Machine, account, project settings, hub, sub-agent | page in the main area (§8.5) | pushed | `DetailPage`, `Page` |
| Add a machine, Add Account, Add Secret, New Skill, Import Skill, Add MCP Server, Fork | sheet, 560 pt (`SheetScaffold`) | system sheet, full width | `SheetScaffold` |
| Draft session | session pane | full screen | `DraftSessionView` |
| Activity (installs, logins, sign-ins) | popover (560 pt) from the header chip | sheet from the toolbar | `ActivityPanel` |
| Toasts (archived, undo) | bottom, centred capsule | same | `ToastView` |

Rules:

- **A side pane never takes width from a phone.** On compact width any pane that is a side pane
  on regular width opens as a sheet instead.
- **Fixed widths only on regular width.** A sheet or popover with a fixed width applies it
  under `#if os(macOS)` or a regular size class only (`SheetScaffold` does this already).
- **Every sheet uses `SheetScaffold`**: title and subtitle, a close button (Esc on the Mac),
  scrolling content, a footer with its one hint line (`hint`) and the primary action on the
  right (§8.8).
- **Sheets never open sheets.** A sheet is a short create flow or a confirmation. What it leads
  to replaces it (Set Up on Other Machines hands its login to Add Account in its place; the
  QR scanner takes Add a machine's place), or is a page. `NoNestedSheetsTests` fails on any view
  that draws a `SheetScaffold` and presents a sheet or a full-screen cover.

Screenshots: `mac-session-inspector.png`, `ios-session-inspector.png` (today's side pane on a
phone), `mac-new-session.png`, `ios-new-session.png`, `mac-machine-settings.png`,
`ios-machine-settings.png`.

---

## 7. Touch targets and input

- **iOS and iPadOS:** every tappable control has at least a 44 × 44 pt hit area. Visual size can
  be smaller (a 32 pt `HeaderLabel` with 6 pt of `contentShape` padding around it); hit size
  cannot. Already compliant: `ActionButton` (48), `ChoiceButton` (48), `InputBox` and
  `ChoiceChips` (44), the iOS `QueueTray` rows (44), `ListAndSession`'s Back (44).
- **Mac:** controls are 28–34 pt (`IconButton` 30, `HeaderLabel` 32, `SidebarRow` 34), with
  hover states, tooltips (`.help`) and a keyboard shortcut for every frequent action (§7.1).
- **Labels never wrap inside a button.** A labelled button that does not fit drops to its icon
  (`ViewThatFits`), keeping the label as its accessibility label.
- **Hover-only actions have a touch equivalent:** the archive button on hover (`SessionLink`) is
  a swipe and a context menu on iOS; the settings gear on hover (`SidebarRow`) also shows on the
  selected row, which is how iPad reaches it.
- **Every icon-only button has an accessibility label** (`IconButton.help`, `HeaderButton`).

### 7.1 Keyboard shortcuts (`Shortcut`, `Keymap`, `CheatSheet`, P26.24)

- **One list.** Every shortcut is a case of `Shortcut`, with its title, group (General, View,
  Go, Session, Artifacts) and default key. Nothing calls `.keyboardShortcut("x")` with a key of
  its own: a control takes `.keyboardShortcut(.find)` and its tooltip `.help("Find in the
  transcript", shortcut: .find)` (or `IconButton`'s and `CircleButton`'s `shortcut:`), which
  read `Keymap`, so a rebound key shows at once in the menu bar, the tooltips and the cheat sheet.
  A tooltip ends with the key in brackets, "Dictate, on this device (⇧⌘D)", and drops it when
  the key is cleared.
- **Defaults** are the keys the app had: ⌘N new session, ⌥⌘N new chat, ⌃⌥⌘D Speak to Chat,
  ⌘R reconnect, ⌘/ the cheat sheet, ⇧⌘\ sidebar, ⌘\ session list, ⌥⌘I events, ⌘1–⌘6 the
  sections, ⌘[ back, ⇧⌘D dictate, ⌘↩ send, ⌘F find, ⌘G and ⇧⌘G next and previous match, ⌘\`
  terminal; in the artifact viewer ⌘[ and ⌘] step, ⌘9 fit width, ⌘- ⌘0 ⌘= zoom, ⌘S save.
  ⌘/ clashes with nothing on the Mac or iPad (⇧⌘/ is the system's Help search).
- **Settings → Shortcuts (Mac)** lists them by group in a grouped form, each with a recorder
  (KeyboardShortcuts) and a reset arrow, and Restore Defaults at the end. A key another
  shortcut has where both can be pressed is refused, naming it; the viewer's keys may repeat
  the window's. While a recorder listens, the app's keys step aside. The typing and list keys
  (Return, ⇧Return, Tab in the composer; J, K, Return, E and ⌘Z on the Board) are listed under
  them as fixed.
- **The cheat sheet** (⌘/, or Help → Keyboard Shortcuts) is a card over a dimmed window: two
  columns of groups, each row a title and its key in a quiet cap (`KeyCaps`), a dash for a
  cleared key. Esc, a click outside or ⌘/ again closes it. On iPad the You page has a Keyboard
  Shortcuts row that opens it; iPad keys are the defaults and are not rebound.
- **Speak to Chat** (⌃⌥⌘D) works with herder in the background: it brings herder forward and,
  with a session or a draft on show, starts or stops dictation in its composer; only with none
  open does it start a new chat, listening. Pressed again it stops.

---

## 8. Design tokens (`Design/`)

### 8.1 Colour (`Theme`)

| token | dark | use |
|---|---|---|
| `background` | `#0A0A0A` | window, transcript |
| `surface` | `#141414` | sidebar, cards, composer, sheets |
| `raised` | `#1A1A1A` | chips, code blocks, secondary buttons, selection |
| `stroke` | `#252525` | dividers, card borders |
| `text` / `secondary` / `tertiary` | `#F7F7F7` / `#D1D1D1` / `#939393` | three text levels |
| `primaryFill` / `primaryStroke` | `#26262B` / `#3D3D44` | the primary button: dark raised fill, lighter border |
| `bubble` / `onBubble` | `#1A1A1A` / `#F7F7F7` | user messages, header buttons |
| `accent` | `#E69F00` | needs you: approvals, questions (TUI `attention`), and nothing else |
| `running` | `#5382EE` | running (TUI `warning`) |
| `waiting` / `idle` | `#999999` / `#666666` | waiting for capacity / idle |
| `failure` | `#D55E00` | error, closed PR, offline host |
| `success` | `#009E73` | passing CI, open PR, done |
| `merged` | `#CC79A7` | merged PR |
| `child` | `#9D8CF0` | child sessions: banner, header edge, composer edge |

Accent, failure, success and merged are the Okabe–Ito colours, distinguishable with colour
blindness. No view uses a literal colour; new colours are added to `Theme` first.

### 8.2 Type, shape, spacing

- Type is the system font at Dynamic Type text styles (`.body`, `.subheadline`, `.footnote`,
  `.caption`); monospace for code, branches and commands (`Theme.mono`, `Theme.monoSmall`).
  Fixed point sizes only for glyphs and the draft's 30 pt question.
- Corners: `Theme.corner` (10 pt) for cards and fields, 8–9 pt for buttons, 18 pt bubbles,
  22 pt composer, capsules for chips and badges.
- Spacing: one layout grid in `Theme` (P16.3). A page's header and content start
  `Theme.margin` from its edges: 24 pt on the Mac, 16 pt on iOS, 16 pt in the 380 pt list
  pane (`Theme.paneMargin`, which `ListAndSession` sets as the `pageMargin` in use). Page
  content runs from the leading edge under the title (`pageColumn()`), at most 920 pt wide;
  the page header is 52 pt high, the sidebar's top bar's height; a section heading's line is
  32 pt; rows are 44 pt with one line and 52 pt with two (iOS rows grow from them); cells sit
  `Theme.cellPadding` (14 pt) from their column's edge. 22 pt between groups; content columns
  760 pt (transcript, Board) and 784 pt (composer).
- The page header fits its pane: below 480 pt its actions are icons with their titles in
  tooltips, and a status that does not fit beside the title takes the line under it, never
  cut. Section headings (TODAY, ACCOUNTS) sit on the rows' content edge, never a full-width
  band. The sidebar's icons share one column and its headings start where the labels do.

### 8.3 Components

| component | file | rule |
|---|---|---|
| `StatusGlyph` | `Design/StatusGlyph.swift` | the state set: running (pulsing blue dot), needs you (accent `!`), waiting (dashed ring), idle (ring), error (`✕`), archived (box), moved (`→`); same order and meaning as the TUI's §3.2 |
| `PRBadge` | `Design/StatusGlyph.swift` | number coloured by PR state, CI mark, `!` for conflicts or changes requested |
| `UsageBar` | `Design/StatusGlyph.swift` | neutral under 70%, accent from 70%, failure from 90%, as the TUI |
| `SessionRow` | `Design/SessionRow.swift` | the one session row (§4.7) |
| `RequestCard`, `ActionButton` | `Design/RequestCard.swift` | approvals and questions; 48 pt buttons |
| `PageHeader`, `SignalStrip`, `SettingsList`, `SortableTable`, `RelativeTime` | `Design/` | the design system (§8.4) |
| `SheetScaffold`, `Field`, `InputBox`, `ChoiceChips`, `DetailRow` | `Design/Sheet.swift` | every sheet and form |
| `Card`, `Chip`, `SectionHeading` | `Design/Theme.swift` | surfaces and headings |
| `ProjectIcon`, `ProviderLogo` | `Design/` | a project's tile; a provider's mark |
| `Pane`, `PaneButton`, `IconButton`, `Sidebar` | `DesktopShell.swift` | the regular-width frame; `PaneButton(prominent:)` is a page's main action |
| `HeaderButton`, `HeaderLabel`, `headerControl`, `HeaderMenuStyle`, `titleLine` | `Design/HeaderButton.swift` | every page, pane and session header's controls (§8.4) |
| `SessionColumn` | `SessionView.swift` | the column the header, banner, transcript and composer share |
| `FlowProgress` | `Design/FlowProgress.swift` | a guided flow's steps (Add a machine): numbered circles on the Mac, bars on the iPhone |

### 8.4 Design system (P14.2)

The rules every screen follows from P14 on, and the component that carries each. A screen todo
adopts them; nothing new is drawn by hand where a component exists. HerderKit's
`DesignSystemScreenshotTests` draws them all on one sheet
([`screenshots/p14-2/design-system.png`](screenshots/p14-2/design-system.png)); each has an
Xcode preview in its file.

- **The header says what is true now** (`PageHeader`, which `Pane` draws). A title at the page
  size, a live status sentence built from the page's state ("9 open · 3 working"), then the
  page's actions, the main one `PaneButton(prominent: true)`. No subtitle explains what the
  page is for: that goes in the empty state or an ⓘ (`InfoButton`). The Activity chip (§4.9)
  sits between the status and the actions.
- **One header control** (`HeaderButton`, `HeaderLabel`, `headerControl`). Every control in a
  page, pane or session header is 32 pt high, 4 pt apart, centred on the title's first line:
  quiet and borderless, tinted only by state (a PR's urgency, a job needing you), `Theme.raised`
  on hover or while its mode is on. A narrow header shows icons alone; a wide one may label
  them, the page's main action in the primary fill (`PaneButton(prominent:)`).
- **Show signal, hide zeros** (`SignalStrip`). A chip per state that is non-zero, coloured by
  its `Urgency`: needs you (amber), failing (red), running (blue), done (green), quiet (grey).
  A chip filters the page to its state; the chosen one clears the filter. With every count
  zero the strip takes no room. Totals go at the bottom or on hover, not in the strip.
- **Three surfaces.** The canvas (`Theme.background`) under every page; a section is a
  `SectionHeading` over rows split by hairlines, with no box; the raised surface
  (`Theme.raised`) for a row's hover and selection and a settings group. A card
  (`Card`, `RequestCard`) only for an object you act on: a request, a machine in its detail page.
- **Settings are rows** (`SettingsList`, `SettingRow`). Grouped under a heading in an inset
  box, with a caption under it when the group needs one; the label on the left with at most
  one line of hint, the control on the right. Longer help goes behind the ⓘ
  (`SettingRow(help:)`).
- **One settings pattern** (P16.28, `Design/SettingsList.swift`). What takes more than a
  control is a `SummaryRow`: an optional mark (an `Avatar`), the title, one line of summary in
  secondary text, the value and a chevron, or an accessory such as a role menu in the
  chevron's place. Clicking it opens a `DetailSheet`: the title with a monospaced id, a
  `SwitchRow` per switch with a sentence that says what it does, the destructive action bottom
  left and Done, in the action colour, bottom right. Its changes apply at once, as on the page.
  A group that grows ends in an `AddRow` ("+ Add person…"). Switches are the settings switch
  (`.toggleStyle(.settings)`): `Theme.switchOn` green on, a clearly dark `Theme.switchOff`
  track off. `Theme.action` blue is for primary sheet buttons, add rows and editable values;
  `Theme.danger` red for what removes or forgets, on its own page only; an `Avatar`'s fill
  comes from `Theme.avatars`, picked by FNV-1a of the person's id so it never changes.
- **Collections are tables** (`SortableTable`). Anything over about four items of one kind.
  A click on a column header sorts by it, again reverses it, and the sorted column shows an
  arrow. Each device keeps each table's sort (`table.<id>.sort` in its defaults). Text sorts as
  Finder does. Where order is personal, rows reorder by dragging instead.
- **Relative time** (`RelativeTime`). "3 min. ago", "yesterday", kept current, with the exact
  time on hover on the Mac and on a long press on iOS. No ISO timestamp reaches the UI.
  Monospace (`Theme.mono`) only for versions, branches, ids and code.
- **Type scale** (`Theme.page`, `.title`, `.body`, `.meta`): 20 page · 14 section and row
  title · 13 body · 11.5 meta (times, counts, hints) on the Mac; on iOS the nearest Dynamic
  Type styles (title 2, headline, subheadline, footnote).
- **One primary button style, never white** (`View.primaryFill(in:on:)`). The dark raised fill
  (`Theme.primaryFill`) with a lighter border (`Theme.primaryStroke`) and semibold
  `Theme.text`. `ActionButton(.primary)`, `PillButton(prominent:)`, `PaneButton(prominent:)`, the
  send button, selected choice chips and selected header buttons all draw it. A page has one
  primary action; the rest are `Theme.raised` secondary buttons.
- **Amber means needs you** (`Theme.accent`), and nothing else uses it.
- **Every problem carries its fix.** Anything warning- or error-coloured has its action
  button beside it.

### 8.5 Detail pages (P14.9)

Objects get pages, actions get sheets. A machine, an account, a project's settings, a hub and
a provider's sub-agent are a `Page`. On the Mac and iPad a page opens over its section in the
main area (`PageStack` in `DesktopShell`), under a breadcrumb of the section and each page on
the way ("Hub › trash-can-01"), each crumb a way back to it and ⌘[ one step back
(`PageTrail`); choosing a section in the sidebar, even the one shown, closes its pages. On iPhone
the same page is pushed on the tab's `NavigationStack` (`NavRoute.page`). Views open and close
pages through the environment's `pages` (`PageNavigator`), so they need not know which.

Every page is a `DetailPage`, top to bottom:

- **Header**: the name, a `StatusChip` ("● Connected · 38 ms"), the live status sentence
  ("owner · 2 running"), the actions on the right.
- **Needs attention** (`NeedsAttention`, `AttentionRow`), only when something is wrong, each
  problem with its fix beside it.
- **Settings** in `SettingsList` groups.
- **About** (`AboutSection`): identifiers such as the fingerprint and host id, collapsed.
- **Danger zone** (`DangerZone`, `DangerButton`): what cannot be undone, asked about first.

Each part marked `detailSection(_:)` (the four above do it themselves) is listed in a section
index on the left of a page with four or more of them, on the Mac and iPad, which scrolls to it.
The index is quiet: the section being read sits on the raised surface, and Danger zone is no
louder than the rest. The page's column is at most `Theme.settingsWidth` (880 pt), centred in
the room beside the index. iPhone has no index.

Changes save as they are made: `Autosave` runs a row's save and its `SettingRow(saved:)` shows a
quiet "Saved" by the control for two seconds, or the error in the hint's place until the next
change. A Save button exists only in create sheets.

The pages' contents are today's settings, regrouped into this anatomy; P14.10–P14.14 redesign
each one (the machine page: §8.7). `DetailPageScreenshotTests` draws the scaffold
([`screenshots/p14-9/detail-page.png`](screenshots/p14-9/detail-page.png)); `DetailPage` has an
Xcode preview.

### 8.6 Account page (P14.11)

`AccountPage` is one login across the machines (`ProviderAccounts.Login`: the accounts with one
provider and email). Its header is the provider's mark, the email or label, a "Signed out" chip
when any machine reports the login signed out (`Account.needs_login`), and "Claude · work · on 2
machines · primary" (or "fallback", or "fallback on trash-can-01" when machines disagree); its
action sets the login up on the first owned machine that lacks it.

- **Limits**: the session and weekly windows as large "18% left" figures, coloured by headroom,
  over a bar and "resets 23:20 · in 2 h 10 min" (`WindowLeft.resetLine`).
- **Last 7 days**: the login's cost and tokens at API prices, with its limit hits and failovers.
- **Machines**: a table (a list on narrow widths) of `AccountMachine` rows: each account's
  machine, its login state (Signed in, Signed out → **Sign in again**, Not set up → **Set up**),
  config directory and open sessions. ⋯ signs in again at any time or changes the config
  directory. Sign in again runs the provider's own login in the account's config directory, as
  a job in Activity (§4.9).
- **Settings**: the display label and Rotation (Primary / Fallback), saved as they change to the
  login's account on every connected machine the user owns.
- **About**: the provider, the email and the account id on each machine.

- **Danger zone**: removing the login's account from a machine the user owns (#734); the same
  as Remove… on its row in Providers (§4.4.2).

The header names the login by its email, as Providers does; a hub login's label is its
subtitle, the hub's proxy is "Hub proxy". The plan and a 7-day sparkline are still to come: the
protocol has no plan and no daily usage. Screenshot:
[`screenshots/p14-11/account-page.png`](screenshots/p14-11/account-page.png)
(`AccountPageScreenshotTests`).

### 8.7 Machine page (P14.10)

`MachinePage`, top to bottom:

- **Header**: the name; the chip says how it is connected and, while connected, the last round
  trip ("Connected · 38 ms"); the status sentence is the user's role and how many sessions run.
  There is no Open Terminal yet: terminals open in a session's worktree only, and a machine
  terminal needs a protocol change.
- **Needs attention** (`MachineAttention`): each account signed out there, with the sessions it
  holds up and since when, fixed by **Sign in again** (a relogin job in Activity); and the CLI
  updates herder can run there, fixed by **Update** / **Update both** / **Update all** (install
  jobs in Activity). Only the owner can fix them; a member sees no updates.
- **Accounts**: a row per account with what is left of its tightest limit as a bar, or "Signed
  out"; it opens the account's page, where its settings are edited. Below, each login the user's
  other machines have that this one lacks, as "Missing here", with **Set Up**; then
  **Add Account**.
- **Provider CLIs**, **MCP servers**.
- **Capacity**: "Turns at once" as a stepper (`TurnLimitRow`), its hint the machine's memory and
  cores and about how many turns fit (`TurnLoad.fit`: a core and 2 GB a turn, a quarter of the
  cores left to the rest); running and waiting turns behind ⓘ.
- **Backup** (`BackupSection`, owners only): the hub it backs up to and how far that got
  ("Caught up · 3m ago"), **Stop…**, and the **Back up sessions** and **Secrets** switches. It
  shows where the machine
  last said it backs up (`Fleet.backupLinks`) while it asks again.
- **Connection**: the connection card (§5.9), the name on this device, and the addresses, which unfold to reorder, add,
  remove and connect through them, with the link's health since the app opened.
- **About** (fingerprint, host id), **Danger zone** (Forget).

Each section is one view listed once in `MachinePage.body`, so a new one (Bots, P15.8) is one
line there. `MachinePageScreenshotTests` draws an owner's page
([`screenshots/p14-10/machine-owner.png`](screenshots/p14-10/machine-owner.png)) and a
member's ([`screenshots/p14-10/machine-member.png`](screenshots/p14-10/machine-member.png)).
In the demo fleet the user is a member on `laptop`, and `devbox` backs up to a hub, so the
app's ScreenshotTests also shoot `mac-machine-backup` and `mac-machine-member`.

### 8.8 Create sheets (P14.17)

A create sheet is one sheet deep and short: its fields, each a label and a control with no hint
under it (an example goes in the placeholder), at most one line of hint beside the footer's one
primary button (`SheetScaffold(hint:)`), and no terminal. What it starts runs in Activity, and
the sheet closes. Add Account, Add Secret, New Skill, Import Skill, Add MCP Server, Import MCP
Servers and Add a machine follow it; Add a machine is a guided flow, with its progress and
one blue forward button per step.

**Add Account** (`AddAccountSheet`, `AddAccountForm`) adds one login on several machines at
once: the provider as tiles, a checklist of the machines (`AccountTarget`; every one it can be
added on starts ticked, or only the one it was opened from; a member's machine, one not
connected, or one without the provider's CLI is disabled with the reason, the last with
**Install** where herder can), and the label. **Log in on N machines** starts one login per
machine in Activity (`Fleet.addAccount(_:on:)`), each under the first id free there, named after
the label (`claude-work`, then `claude-work-2`), and closes. The config directory stays behind a
disclosure. `CreateSheetScreenshotTests` draws it
([`screenshots/p14-17/add-account.png`](screenshots/p14-17/add-account.png)).

The session's **Switch** sheet is gone: the composer's account menu (`FooterMenu`) lists every
account on the machine, the session's provider's first; another provider's account moves the
session onto its default model, and the model menu picks the model.

### 8.9 You page (P22.7)

`YouPage` replaces People › You: Hub's Your devices rows and your row in People open it
(`Page.you`). Top to bottom:

- **Header** (`YouHeader`): your avatar, name and what you are on the machines ("Owner of 5
  machines", "Owner of 3 machines · member of 2").
- **Passkeys**: one row per passkey of yours across the machines (`You`, merged by credential
  id): your name with where it is kept as a tag (Apple Passwords, 1Password…, from the AAGUID
  the machines keep, `PasskeyStore`; no tag when unknown), "Added Oct 3 · on 5 machines" ("on 3
  of 5" when some do not know it), and the one this device signs with (`ThisDevicePasskey`, the
  credential of its last assertion): a blue "This Mac uses it" tag on the Mac, "this iPhone uses
  it" in the summary on the iPhone. A row opens the passkey's sheet; **Add a passkey…** ends the
  group, with a caption saying what a passkey is.
- **Devices**: your Mac, iPhone and terminals, "On 5 of 5 machines · the Mac app" (the machines
  that list it among your devices, of those you are on) or "Signed in with `herder login` · 1
  machine", a "This device" tag on this one and **Sign out…** on the others, asked about first.
  **Add a device…** opens `AddDeviceSheet` while this device has machines to share.
- **Recovery**: one row, "If you lose your devices", opening the Recovery page.

**A passkey's sheet** (`PasskeySheet`, a `DetailSheet`): "Tomas · 1Password", where it is saved,
when it was added, the machines that know it (each ✓), the credential id short and monospaced
last, and what still works once it is gone ("You'll still sign in with your Apple Passwords
passkey. Every machine forgets this one."). **Remove Passkey…** asks first, then removes it from
each machine with an assertion by a passkey that stays; a machine that knows you by it alone
keeps it, and the sheet says so. The last passkey has no Remove.

**Add a passkey** (`AddPasskeySheet`): two choices, in another password manager (the system's
passkey sheet, where you pick it) or on a security key, then **Create Passkey**. It adds the
passkey to every machine you are on, connected ones first, each row live: ✓ added, a spinner
while adding, a dashed ring for next, `!` with the reason where it failed. The first machine
makes it (your passkey approves, then the new one is created from that machine's registration);
the rest learn it from the first's listing, with an assertion by each passkey over their own
challenge. Until one assertion can cover many machines (a `[CONTRACT]` todo), Face ID asks per
machine. A failed machine is left for **Try Again**; closing Face ID stops; a failure after the
passkey was made stops too, rather than make another.

**Recovery** (`RecoveryPage`, `Page.recovery`): "You're covered" in green with "2 passkeys in 2
places, and 3 devices." once you have two passkeys, else a blue suggestion to add a second with
its **Add a passkey…** button; then the three cases: lost one device (sign it out from another),
lost every device (your passkey is synced: I already use herder › I have no other device, then
`herder claim`), and lost your passkeys too (`herder claim` on each machine, then remove the old
you). `YouScreenshotTests` draws the page, both sheets and Recovery, at the Mac's and the
iPhone's widths.

---

## 9. Screenshots

[`docs/screenshots/p7-20`](screenshots/p7-20) has every main screen as `main` draws it today,
against a fake daemon with sessions in every state: the Mac at 1432 × 859 pt (`mac-*.png`) and
an iPhone 18 Pro simulator (`ios-*.png`). They show today's state, including the gaps below; the
iPhone layout fixes land in P7.21.

| screen | Mac | iPhone |
|---|---|---|
| Board | `mac-home.png`, `mac-sidebar-expanded.png` | `ios-home.png` |
| Project / Projects | `mac-project.png` | `ios-projects.png` |
| Hub, machine settings | `mac-machines.png`, `mac-machine-settings.png` | `ios-machines.png`, `ios-machine-settings.png` |
| Session (idle, approval, running) | `mac-session.png`, `mac-session-approval.png`, `mac-session-running.png` | `ios-session.png`, `ios-session-keyboard.png`, `ios-session-approval.png`, `ios-session-running.png` |
| Session menu | — | `ios-session-menu.png` |
| **Bots** (under Chats) | the bots' conversations, a section a bot, apart from your own chats; their settings one step in | — | `BotSessions`, `BotSettingsView` |
| Inspector | `mac-session-inspector.png` | `ios-session-inspector.png` |
| Terminal | `mac-session-terminal.png` | — |
| New session | `mac-new-session.png` | `ios-new-session.png`, `ios-new-session-path.png` |
| Narrow window | `mac-narrow.png` | — |

`CatchingUpScreenshotTests` draws sessions catching up after a reconnect: the Mac's list pane
beside the open one (`catching-up-mac.png`) and that session at an iPhone's width
(`catching-up-iphone.png`).

`FailureCardScreenshotTests` draws the auth card, under the "Needs sign-in" chip and a held
message, at the Mac's transcript width and an iPhone's (`auth-card-mac.png`,
`auth-card-iphone.png`).

---

## 10. Where the apps differ today


None known: every gap found when this spec was written (P7.21–P7.27) is closed.
