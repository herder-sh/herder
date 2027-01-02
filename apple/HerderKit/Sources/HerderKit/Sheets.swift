import Herder
import SwiftUI
#if os(iOS)
import UIKit
#else
import AppKit
#endif

/// The sheets the app presents: short create flows only. Objects open as pages (`Page`).
enum AppSheet: Identifiable, Hashable {
    /// Add a machine, on one of its tabs; on a hub a machine backs up to, to sign in to; or,
    /// on the iPhone, with the camera on.
    case addMachine(MachineSource = .install, hub: UnpairedHub? = nil, scanning: Bool = false)
    /// A new session: pick its project first.
    case newSession
    /// A new project: a first session in a repository herder does not list yet.
    case newProject
    /// A new provider account, on as many machines as are ticked.
    case addAccount
    /// The installs, logins and sign-ins running, as a sheet on the iPhone.
    case activity
    /// A new skill, or one of the library's to edit.
    case skill(SkillEditing)
    /// A skill to import into the library.
    case importSkill
    /// A new chat bot of a kind, Slack's or Telegram's: pick its machine first.
    case addBot(BotKind)
    /// A one-time link that lets someone new join your machines: every one you can invite to,
    /// or only this one.
    case invite(HostId?)
    /// Approving a new machine's `herder://own` link, a terminal's `herder://login` one, or a
    /// browser's `herder://browser` one.
    case approve(ApprovalRequest)
    /// Approving a browser's sign-in by the code it shows, typed.
    case approveBrowser
    /// Hub › Add: what you are adding, then its one step; or straight on the step for one.
    case add(AddChoice? = nil)
    /// Signing in to the machines of another device's `herder://fleet` link.
    case join(FleetLink)
    /// Joining the machines of a teammate's `herder://invite` link, with a passkey of your own.
    case acceptInvite(InviteLink)
    /// Moving your machines' old per-machine users to your passkey, and the users that need a
    /// decision: from People (Hub's Needs you), while a machine you own is not moved yet.
    case claim(ClaimPlan)

    var id: Self { self }

    /// Whether `sheet` is Add machine, or Add, which goes on to A computer to run agents for
    /// the `herder://own` link `herder service install` opens itself (`Fleet.openedClaim`).
    static func takesClaims(_ sheet: AppSheet?) -> Bool {
        switch sheet {
        case .addMachine?, .add?: true
        default: false
        }
    }
}

extension AppSheet {
    @MainActor @ViewBuilder
    func view(fleet: Fleet, drafted: @escaping (Draft) -> Void, openMachine: @escaping (HostId) -> Void,
              present: @escaping (AppSheet) -> Void) -> some View {
        switch self {
        case .addMachine(let source, let hub, let scanning):
            AddMachineSheet(fleet: fleet, source: source, hub: hub, scanning: scanning,
                            present: present, drafted: drafted)
        case .newSession: ProjectPicker(fleet: fleet, newProject: false, picked: drafted)
        case .newProject: ProjectPicker(fleet: fleet, newProject: true, picked: drafted)
        case .addAccount: AddAccountSheet(fleet: fleet)
        case .activity: ActivitySheet(fleet: fleet)
        case .skill(let editing): SkillEditorSheet(fleet: fleet, editing: editing)
        case .importSkill: SkillImportSheet(fleet: fleet)
        case .addBot(let kind): AddBotSheet(fleet: fleet, kind: kind)
        case .invite(let hostId):
            InviteSheet(fleet: fleet, only: hostId)
        case .approve(let request) where request.kind == .browser:
            BrowserApproveSheet(fleet: fleet, link: request)
        case .approve(let request):
            ApproveSheet(fleet: fleet, request: request, open: openMachine) { present(.addMachine(.hasHerder)) }
        case .approveBrowser:
            BrowserApproveSheet(fleet: fleet)
        case .claim(let plan):
            ClaimSheet(fleet: fleet, plan: plan)
        case .add(let choice):
            AddSheet(fleet: fleet, start: choice, present: present, drafted: drafted)
        case .join(let link):
            JoinFleetSheet(fleet: fleet, link: link)
        case .acceptInvite(let link):
            JoinInviteSheet(fleet: fleet, link: link)
        }
    }
}

/// A session about to start: where it runs. The chat opens empty, with its account, model
/// and permissions preselected; the first prompt creates it.
struct Draft: Codable, Hashable, Identifiable {
    var hostId: HostId
    /// The project to start in, or `nil` for `repo`; neither for a chat.
    var projectId: String?
    var repo: String?
    /// Its own id, so a project can have several; `nil` for one kept by a herder that had one
    /// draft a project.
    var token: String? = UUID().uuidString
    var id: String { key }
    /// What the draft is kept on this device by, on whichever machine.
    var key: String { token ?? place }
    /// Its project or path, and one place for every chat: what the machine and permissions last
    /// picked are remembered by.
    var place: String { projectId ?? repo ?? Self.chatKey }
    /// Whether it starts a chat, a session about no project.
    var isChat: Bool { projectId == nil && repo == nil }

    /// The place of every chat draft; no project id or path is ever this.
    static let chatKey = "chat"

    /// What creating its session names: the project when known, else the path; the daemon
    /// takes exactly one. A just-added project keeps its path only to show it.
    var createArguments: (repo: String?, projectId: String?) {
        projectId == nil ? (repo, nil) : (nil, projectId)
    }

    /// A chat on the connected machine, not a hub, last picked for a chat on this device, else
    /// the first.
    @MainActor
    static func chat(fleet: Fleet) -> Draft? {
        let candidates = fleet.machines.filter { $0.connection == .connected && $0.hosts.isEmpty }.map(\.hostId)
        return machine(among: candidates, last: MachinePreference.last(for: chatKey), newest: nil)
            .map { Draft(hostId: $0) }
    }

    /// A draft in a project, on the connected machine that has it that `machine` picks.
    @MainActor
    static func inProject(_ projectId: String, fleet: Fleet) -> Draft? {
        let candidates = fleet.machines
            .filter { $0.connection == .connected && $0.projects.contains { $0.projectId == projectId } }
        return machine(for: projectId, among: candidates.map(\.hostId), fleet: fleet)
            .map { Draft(hostId: $0, projectId: projectId) }
    }

    /// Where a new session in a project starts, of `candidates`: the machine last picked for a
    /// new session in the project on this device, else the one the project's newest session ran on, else the
    /// first.
    @MainActor
    static func machine(for projectId: String, among candidates: [HostId], fleet: Fleet) -> HostId? {
        let newest = fleet.lists.projects.first { $0.projectId == projectId }?.sessions
            .compactMap { session in fleet.session(session.key).map { (session.key.hostId, $0.updatedAt ?? .distantPast) } }
            .max { $0.1 < $1.1 }?.0
        return machine(among: candidates, last: MachinePreference.last(for: projectId), newest: newest)
    }

    static func machine(among candidates: [HostId], last: HostId?, newest: HostId?) -> HostId? {
        [last, newest].compactMap { $0 }.first(where: candidates.contains) ?? candidates.first
    }
}

/// Picks where a new session runs, as a palette: one row per project, across machines, the most
/// recently used first, then a repository on a machine for a new project: one there already, or
/// one the machine clones. The chat opens on the machine last picked for a new session in the
/// project, else the one the project was used on last; it can change there.
// screen: new-session
struct ProjectPicker: View {
    let fleet: Fleet
    let newProject: Bool
    let picked: (Draft) -> Void
    var existingProjectId: String? = nil
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var other = false
    @State private var hostId: HostId = ""
    @State private var input = ProjectRepositoryInput()
    @State private var submitting = false
    @FocusState private var searching: Bool

    /// Machines that run sessions: connected, and not a hub.
    private var machines: [Machine] {
        fleet.machines.filter { machine in
            machine.connection == .connected && machine.hosts.isEmpty
                && !machine.projects.contains { $0.projectId == existingProjectId }
        }
    }

    typealias Row = (id: String, name: String, machines: [Machine])

    /// Each project once, with the machines that have it.
    private var projects: [Row] {
        var order: [String] = []
        var groups: [String: (name: String, machines: [Machine])] = [:]
        for machine in machines {
            for project in machine.projects {
                if groups[project.projectId] == nil { order.append(project.projectId) }
                groups[project.projectId, default: (project.name, [])].machines.append(machine)
            }
        }
        let needle = query.trimmingCharacters(in: .whitespaces).lowercased()
        let rows: [Row] = order.compactMap { id in groups[id].map { (id, $0.name, $0.machines) } }
            .filter { needle.isEmpty || $0.name.lowercased().contains(needle) }
        return Self.ranked(rows, by: fleet.lists.projects)
    }

    /// `rows` with the project a session last did something in first, as `groups` rank them;
    /// one no group ranks goes last, by name.
    nonisolated static func ranked(_ rows: [Row], by groups: [ProjectGroup]) -> [Row] {
        let recency = Dictionary(groups.map { ($0.id, $0.recency) }) { first, _ in first }
        return rows.sorted { a, b in
            (recency[a.id] ?? .max, a.name.lowercased()) < (recency[b.id] ?? .max, b.name.lowercased())
        }
    }

    var body: some View {
        Group {
            if newProject || other { pathForm } else { palette }
        }
        .onAppear {
            hostId = machines.first?.hostId ?? ""
            searching = !newProject
        }
        .onChange(of: hostId) {
            input.changeMachine()
        }
        // Clones go into the machine's own projects folder unless moved; owners only, as cloning is.
        .task(id: hostId) {
            guard !hostId.isEmpty, let dir = try? await fleet.projectsDir(on: hostId) else { return }
            input.setProjectsDir(dir)
        }
        .onChange(of: input.cloning) { input.addError = nil }
        .onChange(of: input.repo) { input.addError = nil }
        .onChange(of: input.url) { input.addError = nil }
        .onChange(of: input.into) { input.addError = nil }
    }

    /// The projects to start in, filtered as you type, then a row that adds one.
    private var palette: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.p12) {
                Image(systemName: "magnifyingglass").foregroundStyle(Theme.tertiary)
                TextField("Start a session in…", text: $query)
                    .textFieldStyle(.plain)
                    .font(Theme.page.weight(.regular))
                    .foregroundStyle(Theme.text)
                    .focused($searching)
                    .onSubmit {
                        if let first = projects.first { pick(first.id, first.machines) }
                    }
            }
            .padding(.horizontal, Space.p16)
            .frame(height: Theme.headerHeight)
            Rectangle().fill(Theme.stroke).frame(height: 1)
            ScrollView {
                VStack(alignment: .leading, spacing: Space.p2) {
                    if machines.isEmpty {
                        PaletteNote(text: "No machine is connected.")
                    } else if projects.isEmpty && !query.trimmingCharacters(in: .whitespaces).isEmpty {
                        PaletteNote(text: "No project matches “\(query.trimmingCharacters(in: .whitespaces))”.")
                    }
                    ForEach(projects, id: \.id) { project in
                        PickRow(title: project.name, detail: project.machines.map(\.name).joined(separator: ", "),
                                symbol: "shippingbox", icon: ProjectIcon(projectId: project.id, name: project.name, image: fleet.projectIcon(project.id))) {
                            pick(project.id, project.machines)
                        }
                    }
                    PickRow(title: "Add project…", detail: "", symbol: "plus") { other = true }
                }
                .padding(Space.p8)
            }
            #if os(macOS)
            .frame(maxHeight: 360)
            #endif
        }
        // A palette on the Mac; on iOS it fills the system sheet.
        #if os(macOS)
        .frame(width: 520)
        .fixedSize(horizontal: false, vertical: true)
        #else
        .frame(maxHeight: .infinity, alignment: .top)
        .presentationBackground(Theme.sheet)
        #endif
        .layer(.sheet)
        .forcedColorScheme()
    }

    /// Choose the machine first; repository paths always belong to that machine.
    private var pathForm: some View {
        SheetScaffold(title: "Add project", subtitle: "A repository on the machine where you’ll work.",
                      height: input.cloning ? 520 : 640, busy: submitting) {
            if machines.isEmpty {
                Text(existingProjectId == nil ? "Connect a machine to add a project." : "No other connected machine is available for this project.")
                    .font(Theme.body).foregroundStyle(Theme.secondary)
            } else {
                FormField(label: "Machine") {
                    Picker("Machine", selection: $hostId) {
                        ForEach(machines, id: \.hostId) { machine in
                            Text(machine.name).tag(machine.hostId)
                        }
                    }
                    .labelsHidden().pickerStyle(.menu)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .disabled(submitting)
                FormField(label: "Repository", help: input.cloning
                          ? "GitHub owner/repo or a git URL. Uses this machine’s git login."
                          : "A folder on \(machines.first { $0.hostId == hostId }?.name ?? "the machine"): type its path or pick it below.",
                          error: input.addError ?? "") {
                    VStack(alignment: .leading, spacing: Space.p8) {
                        Picker("Repository", selection: $input.cloning) {
                            Text("Existing folder").tag(false)
                            Text("Clone").tag(true)
                        }
                        .pickerStyle(.segmented).labelsHidden().fixedSize()
                        repositoryFields
                    }
                }
                .disabled(submitting)
                if input.addError != nil && input.cloning {
                    Callout(tone: .info, title: "Already cloned there?",
                            message: "If this folder already holds the repository, add it as it is.") {
                        Button("Use existing folder") { input.useExistingRepository() }
                            .buttonStyle(.secondary)
                            .disabled(submitting)
                    }
                }
            }
        } footer: {
            Spacer()
            ActionButton(title: input.cloning ? "Clone and add" : "Add project", style: .primary) {
                await submitPath()
            }
            .frame(width: 180)
            .disabled(!pathReady || submitting)
            .keyboardShortcut(.defaultAction)
        }
    }

    @ViewBuilder private var repositoryFields: some View {
        if input.cloning {
            TextInput(placeholder: "owner/repo", text: $input.url, mono: true)
                .onChange(of: input.url) { old, new in
                    input.updateCloneDestination(from: old, to: new)
                }
            HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                Text("Into").font(Theme.meta).foregroundStyle(Theme.tertiary)
                if input.changingLocation {
                    TextInput(placeholder: "~/Projects/project", text: $input.into, mono: true)
                } else {
                    TranscriptText(input.into.isEmpty ? "—" : input.into,
                                   style: .caption, monospaced: true, color: Theme.secondary)
                }
                Spacer(minLength: 0)
                Button(input.changingLocation ? "Done" : "Change…") { input.changingLocation.toggle() }
                    .buttonStyle(.ghost).controlSize(.small)
            }
        } else {
            TextInput(placeholder: "~/Projects/project", text: $input.repo, mono: true)
            FolderBrowser(fleet: fleet, hostId: hostId, picked: $input.repo)
                .id(hostId)
                .frame(height: 220)
        }
    }

    private func pick(_ projectId: String, _ candidates: [Machine]) {
        guard let hostId = Draft.machine(for: projectId, among: candidates.map(\.hostId), fleet: fleet) else { return }
        picked(Draft(hostId: hostId, projectId: projectId))
        dismiss()
    }

    private var pathReady: Bool {
        let path = (input.cloning ? input.into : input.repo).trimmingCharacters(in: .whitespaces)
        let source = input.cloning ? !input.url.trimmingCharacters(in: .whitespaces).isEmpty : true
        return machines.contains { $0.hostId == hostId } && source && (path.hasPrefix("/") || path.hasPrefix("~/"))
    }

    /// The folder a clone of `url` goes into by default: one named after the repository, in the
    /// machine's projects folder `dir`.
    nonisolated static func cloneFolder(_ url: String, in dir: String = "~/Projects") -> String {
        var name = url.trimmingCharacters(in: .whitespaces)
        while name.hasSuffix("/") { name.removeLast() }
        name = String(name.split(whereSeparator: { $0 == "/" || $0 == ":" }).last ?? "")
        if name.hasSuffix(".git") { name.removeLast(4) }
        var dir = dir
        while dir.hasSuffix("/") { dir.removeLast() }
        return name.isEmpty ? "" : "\(dir)/\(name)"
    }

    /// Registers the repository as a project on the machine, cloning it there first when asked,
    /// then opens a chat in it.
    private func submitPath() async {
        guard pathReady, !submitting else { return }
        submitting = true
        input.addError = nil
        defer { submitting = false }
        let path = (input.cloning ? input.into : input.repo).trimmingCharacters(in: .whitespaces)
        let cloneURL = input.url.trimmingCharacters(in: .whitespaces)
        do {
            let projectId = input.cloning
                ? try await fleet.cloneProject(cloneURL, into: path, on: hostId)
                : try await fleet.addProject(path, on: hostId)
            picked(Draft(hostId: hostId, projectId: projectId, repo: path))
            dismiss()
        } catch {
            input.addError = describe(error)
        }
    }
}

/// Repository input belongs to one machine. Keep its transitions testable without a daemon.
struct ProjectRepositoryInput {
    var repo = ""
    var cloning = false
    var url = ""
    var into = ""
    /// The machine's projects folder, where a clone goes unless moved.
    var projectsDir = "~/Projects"
    var changingLocation = false
    var addError: String?

    mutating func changeMachine() {
        repo = ""
        projectsDir = "~/Projects"
        into = ProjectPicker.cloneFolder(url, in: projectsDir)
        changingLocation = false
        addError = nil
    }

    mutating func updateCloneDestination(from old: String, to new: String) {
        if into.isEmpty || into == ProjectPicker.cloneFolder(old, in: projectsDir) {
            into = ProjectPicker.cloneFolder(new, in: projectsDir)
        }
    }

    mutating func useExistingRepository() {
        repo = into
        cloning = false
        changingLocation = false
        addError = nil
    }

    /// Moves a clone left in the projects folder to the machine's own, `dir`.
    mutating func setProjectsDir(_ dir: String) {
        if into.isEmpty || into == ProjectPicker.cloneFolder(url, in: projectsDir) {
            into = ProjectPicker.cloneFolder(url, in: dir)
        }
        projectsDir = dir
    }
}

private struct PickRow: View {
    let title: String
    let detail: String
    let symbol: String
    /// A project's tile, in the symbol's place.
    var icon: ProjectIcon?
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.p12) {
                Group {
                    if let icon { icon } else { Image(systemName: symbol).foregroundStyle(Theme.secondary) }
                }
                .frame(width: 20)
                Text(title).font(Theme.label).foregroundStyle(Theme.text).lineLimit(1)
                    .layoutPriority(1)
                Spacer(minLength: Space.p12)
                Text(detail).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1).truncationMode(.middle)
            }
            .padding(.horizontal, Space.p12)
            .frame(minHeight: ControlHeight.lg)
            .background(hovering ? Theme.hover : .clear, in: .rect(cornerRadius: Radius.sm))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

/// A line in the palette where its rows would be, saying why there are none.
private struct PaletteNote: View {
    let text: String

    var body: some View {
        Text(text).font(Theme.body).foregroundStyle(Theme.secondary)
            .padding(.horizontal, Space.p12)
            .frame(minHeight: ControlHeight.lg, alignment: .leading)
    }
}

/// An address of a machine, numbered in its order: "In use", a Connect under way or the
/// button that starts one, the buttons that move and remove it, and why a Connect failed.
struct AddressRow: View {
    let index: Int
    /// The address as shown: a route through a hub names the hub.
    let address: String
    let count: Int
    let status: AddressStatus
    /// A Connect is under way, through any address.
    let busy: Bool
    let connect: () -> Void
    let move: (_ to: Int) -> Void
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p4) {
            HStack(spacing: Space.p8) {
                Text("\(index + 1)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                    .frame(minWidth: 12, alignment: .leading)
                TranscriptText(address, style: .caption, monospaced: true)
                statusView
                Spacer(minLength: Space.p8)
                HStack(spacing: Space.p2) {
                    IconButton(symbol: "chevron.up", help: "Move up") { move(index - 1) }
                        .disabled(index == 0)
                    IconButton(symbol: "chevron.down", help: "Move down") { move(index + 1) }
                        .disabled(index == count - 1)
                    IconButton(symbol: "minus.circle", help: "Remove address", action: remove)
                        .disabled(count == 1)
                }
                .controlSize(.small)
            }
            if case .failed(let message) = status {
                Label(message, systemImage: "exclamationmark.circle.fill")
                    .font(Theme.meta).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 20)
            }
        }
    }

    @ViewBuilder
    private var statusView: some View {
        switch status {
        case .inUse:
            Badge("In use", tone: .success, dot: true)
        case .connecting:
            HStack(spacing: Space.p6) {
                ProgressView().controlSize(.mini)
                Text("Connecting…").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        case .available, .failed:
            Button("Connect", action: connect)
                .buttonStyle(.secondary).controlSize(.small)
                .help("Move to the top and reconnect through this address now")
                .disabled(busy)
        }
    }
}

/// What an address in a machine's settings shows beside it.
enum AddressStatus: Equatable {
    /// The connection uses it.
    case inUse
    /// A Connect through it is under way.
    case connecting
    /// The last Connect through it failed, with why; it can be tried again.
    case failed(String)
    /// Not in use; Connect switches the connection to it.
    case available

    /// An address a Connect failed on, and why.
    struct Failure: Equatable {
        let address: String
        let message: String
    }

    /// `address`'s status, given the address the connection uses, the one a Connect is
    /// switching to, and the last Connect's failure.
    init(address: String, inUse: String?, connecting: String?, failure: Failure?) {
        if address == connecting {
            self = .connecting
        } else if address == inUse {
            self = .inUse
        } else if let failure, failure.address == address {
            self = .failed(failure.message)
        } else {
            self = .available
        }
    }
}

/// How a link performs, judged from the client core's round trips: a verdict and what to
/// look at when it is not good.
struct LinkVerdict: Equatable {
    enum Level { case good, fair, poor }
    let level: Level
    let summary: String
    var advice = ""

    init(level: Level, summary: String, advice: String = "") {
        self.level = level
        self.summary = summary
        self.advice = advice
    }

    /// `nil` until a round trip has been measured.
    init?(_ quality: ConnectionQuality) {
        guard let average = quality.averageRttMs else { return nil }
        let spread = (quality.maxRttMs ?? average) - (quality.minRttMs ?? average)
        if quality.missedPongs > 0 {
            self.init(level: .poor, summary: "\(quality.missedPongs) ping\(quality.missedPongs == 1 ? "" : "s") went unanswered",
                      advice: "The network drops packets or the machine stalls. Check its load, and its network or VPN.")
        } else if average >= 300 {
            self.init(level: .poor, summary: "Slow: \(average) ms on average",
                      advice: "Sending and streaming will lag. A direct route (not relayed) or a closer network helps.")
        } else if spread >= 200 && spread > average {
            self.init(level: .fair, summary: "Unsteady: \(quality.minRttMs ?? 0)–\(quality.maxRttMs ?? 0) ms",
                      advice: "Round trips vary a lot, often Wi-Fi or a busy uplink.")
        } else if average >= 120 {
            self.init(level: .fair, summary: "Usable: \(average) ms on average")
        } else {
            self.init(level: .good, summary: "Fast: \(average) ms on average")
        }
    }
}

/// A machine's round trips: the numbers, a verdict, and the recent ones as bars.
// screen: link-quality
struct LinkQualityView: View {
    let quality: ConnectionQuality
    let roundTrips: [RoundTrip]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            HStack(spacing: Space.p20) {
                stat("Round trip", quality.lastRttMs.map { "\($0) ms" } ?? "—")
                stat("Average", quality.averageRttMs.map { "\($0) ms" } ?? "—")
                stat("Range", quality.minRttMs.flatMap { min in quality.maxRttMs.map { "\(min)–\($0) ms" } } ?? "—")
                stat("Missed", "\(quality.missedPongs)")
            }
            if roundTrips.count > 1 { bars }
            if let verdict = LinkVerdict(quality) {
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Circle().fill(color(verdict.level)).frame(width: 8, height: 8)
                    VStack(alignment: .leading, spacing: Space.p2) {
                        Text(verdict.summary).font(Theme.title).foregroundStyle(Theme.text)
                        if !verdict.advice.isEmpty {
                            Text(verdict.advice).font(Theme.meta).foregroundStyle(Theme.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            } else {
                Text("Measuring…").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
    }

    /// The last round trips, newest on the right, scaled to the slowest.
    private var bars: some View {
        let recent = Array(roundTrips.suffix(60))
        let top = Double(max(recent.map(\.milliseconds).max() ?? 1, 50))
        return HStack(alignment: .bottom, spacing: 2) {
            ForEach(Array(recent.enumerated()), id: \.offset) { _, trip in
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(trip.milliseconds >= 300 ? Theme.failure : trip.milliseconds >= 120 ? Theme.attention : Theme.success)
                    .frame(width: 4, height: max(2, 36 * Double(trip.milliseconds) / top))
                    .help("\(trip.milliseconds) ms at \(trip.at.formatted(date: .omitted, time: .standard))")
            }
        }
        .frame(height: 36, alignment: .bottom)
    }

    private func color(_ level: LinkVerdict.Level) -> Color {
        switch level {
        case .good: Theme.success
        case .fair: Theme.attention
        case .poor: Theme.failure
        }
    }

    private func stat(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: Space.p2) {
            Text(value).font(Theme.heading.monospacedDigit()).foregroundStyle(Theme.text)
            Text(label).font(Theme.meta).foregroundStyle(Theme.tertiary)
        }
    }
}

/// A machine's connection over its log: how long it has been up, how often it came back, and
/// how long it was down.
struct ConnectionHealth {
    /// A stretch of the log that kept failing the same way, or one other state.
    struct Run {
        let state: ConnectionState
        let at: Date
        var times: Int
        var lasted: TimeInterval
    }

    /// The log with retries that fail alike folded into one run: a failure and the reconnect
    /// attempt after it repeat until something else happens.
    static func runs(_ log: [ConnectionChange], now: Date) -> [Run] {
        var runs: [Run] = []
        for (index, change) in log.enumerated() {
            let lasted = (index + 1 < log.count ? log[index + 1].at : now).timeIntervalSince(change.at)
            if change.state == .connecting, index + 1 < log.count, let last = runs.last,
               last.state == log[index + 1].state, case .disconnected = last.state {
                runs[runs.count - 1].lasted += lasted
                continue
            }
            if let last = runs.last, last.state == change.state, case .disconnected = change.state {
                runs[runs.count - 1].times += 1
                runs[runs.count - 1].lasted += lasted
                continue
            }
            runs.append(Run(state: change.state, at: change.at, times: 1, lasted: lasted))
        }
        return runs
    }

    let currentUp: TimeInterval?
    let reconnects: Int
    let down: TimeInterval

    init(log: [ConnectionChange], now: Date) {
        var reconnects = 0
        var down: TimeInterval = 0
        var connectedOnce = false
        for (index, change) in log.enumerated() {
            let end = index + 1 < log.count ? log[index + 1].at : now
            if case .disconnected = change.state { down += end.timeIntervalSince(change.at) }
            if change.state == .connected {
                if connectedOnce { reconnects += 1 }
                connectedOnce = true
            }
        }
        self.reconnects = reconnects
        self.down = down
        currentUp = log.last.flatMap { $0.state == .connected ? now.timeIntervalSince($0.at) : nil }
    }
}

/// Copies text to the clipboard, confirming with a check mark.
struct CopyButton: View {
    let text: String
    @State private var copied = false

    var body: some View {
        Button {
            Clipboard.string = text
            copied = true
        } label: {
            Image(systemName: copied ? "checkmark" : "doc.on.doc")
        }
        .buttonStyle(IconButtonStyle())
        .help("Copy")
        .accessibilityLabel(copied ? "Copied" : "Copy")
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

enum Clipboard {
    @MainActor static var string: String? {
        get {
            #if os(iOS)
            UIPasteboard.general.string
            #else
            NSPasteboard.general.string(forType: .string)
            #endif
        }
        set {
            #if os(iOS)
            UIPasteboard.general.string = newValue
            #else
            NSPasteboard.general.clearContents()
            if let newValue { NSPasteboard.general.setString(newValue, forType: .string) }
            #endif
        }
    }
}

/// A machine's folders, browsed through the daemon: git repositories are marked; picking one
/// sets the path.
// screen: folder-browser
struct FolderBrowser: View {
    let fleet: Fleet
    let hostId: HostId
    @Binding var picked: String
    @State private var path = "~"
    @State private var entries: [DirectoryEntry] = []
    @State private var error: String?
    @State private var loading = false
    /// The start of a folder name being typed, which the shown folders match.
    @State private var filter = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.p4) {
                IconButton(symbol: "chevron.up", help: "Parent folder") { open(parent) }
                    .controlSize(.small)
                    .disabled(path == "/")
                Text(path).font(Theme.monoSmall).foregroundStyle(Theme.secondary).lineLimit(1).truncationMode(.head)
                Spacer(minLength: 0)
                if loading { ProgressView().controlSize(.mini).tint(Theme.tertiary) }
            }
            .padding(.horizontal, Space.p4)
            .frame(height: ControlHeight.md)
            Rectangle().fill(Theme.stroke).frame(height: 1)
            if let error {
                // A routine note in the list's place (a machine not paired with this device, a
                // folder it cannot read): secondary text and a neutral glyph, never red.
                Label(error, systemImage: "lock")
                    .font(Theme.meta).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(Space.p12)
                Spacer(minLength: 0)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(entries.filter { $0.isDir && (filter.isEmpty || $0.name.lowercased().hasPrefix(filter)) },
                                id: \.name) { entry in
                            let full = join(path, entry.name)
                            Button {
                                if entry.isRepo { picked = full } else { open(full) }
                            } label: {
                                HStack(spacing: Space.p8) {
                                    SwiftUI.Image(systemName: entry.isRepo ? "shippingbox.fill" : "folder")
                                        .foregroundStyle(entry.isRepo ? Theme.text : Theme.tertiary)
                                        .frame(width: 18)
                                    Text(entry.name).font(Theme.body).foregroundStyle(Theme.text).lineLimit(1)
                                    if entry.isRepo { Text("repository").font(Theme.meta).foregroundStyle(Theme.tertiary) }
                                    Spacer(minLength: 0)
                                    if picked == full {
                                        SwiftUI.Image(systemName: "checkmark").font(Theme.label).foregroundStyle(Theme.text)
                                    }
                                    if entry.isRepo {
                                        IconButton(symbol: "chevron.right", help: "Open the folder") { open(full) }
                                            .controlSize(.small)
                                    }
                                }
                                .padding(.horizontal, Space.p12)
                                .frame(height: ControlHeight.md)
                                .background(picked == full ? Theme.raised : .clear)
                                .contentShape(.rect)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
        .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
        .clipShape(.rect(cornerRadius: Radius.sm))
        .task { await load(picked.isEmpty ? "~" : picked) }
        // Typing browses: a path ending in "/" opens that folder; otherwise its folder is
        // shown, filtered to names starting with what follows the last "/".
        .task(id: picked) {
            let typed = picked.trimmingCharacters(in: .whitespaces)
            guard typed.hasPrefix("/") || typed.hasPrefix("~"), typed != path, !isEntry(typed) else {
                filter = ""
                return
            }
            let (folder, start) = FolderBrowser.split(typed)
            filter = start.lowercased()
            guard folder != path else { return }
            try? await Task.sleep(for: .milliseconds(300))
            await load(folder, quiet: true)
        }
    }

    /// A typed path as the folder to list and the start of a name in it.
    static func split(_ typed: String) -> (folder: String, start: String) {
        if typed == "~" { return ("~", "") }
        if typed.hasSuffix("/") { return (typed.count > 1 ? String(typed.dropLast()) : typed, "") }
        guard let slash = typed.lastIndex(of: "/") else { return (typed, "") }
        let folder = slash == typed.startIndex ? "/" : String(typed[..<slash])
        return (folder, String(typed[typed.index(after: slash)...]))
    }

    /// Whether the path is one of the shown folders, picked rather than typed.
    private func isEntry(_ full: String) -> Bool {
        entries.contains { join(path, $0.name) == full }
    }

    private var parent: String {
        let trimmed = path.hasSuffix("/") && path.count > 1 ? String(path.dropLast()) : path
        guard let slash = trimmed.lastIndex(of: "/") else { return "/" }
        return slash == trimmed.startIndex ? "/" : String(trimmed[..<slash])
    }

    private func join(_ base: String, _ name: String) -> String {
        base.hasSuffix("/") ? base + name : base + "/" + name
    }

    private func open(_ next: String) {
        Task { await load(next) }
    }

    /// Lists a folder and makes it the path; `quiet` keeps the last listing when a half-typed
    /// path does not exist.
    private func load(_ next: String, quiet: Bool = false) async {
        loading = true
        defer { loading = false }
        do {
            let listing = try await fleet.listDirectory(next, on: hostId)
            path = listing.path
            entries = listing.entries.sorted { ($0.isRepo ? 0 : 1, $0.name.lowercased()) < ($1.isRepo ? 0 : 1, $1.name.lowercased()) }
            error = nil
            if !quiet { picked = listing.path }
        } catch {
            if !quiet { self.error = describe(error) }
        }
    }
}
