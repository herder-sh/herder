import Herder
import SwiftUI
import os

/// A sheet over the MCP servers: adding one, editing one on a machine, or importing JSON.
enum McpSheet: Identifiable {
    case add(targets: Set<HostId>)
    case edit(HostId, McpServerSettings)
    case importJSON(targets: Set<HostId>)

    var id: String {
        switch self {
        case .add: "add"
        case .edit(let host, let server): "edit-\(host)-\(server.name)"
        case .importJSON: "import"
        }
    }
}

extension Fleet {
    /// The machines that run sessions and so take MCP servers: a hub runs none.
    var mcpMachines: [Machine] { machines.filter { $0.hosts.isEmpty && $0.role != nil } }

    /// The machines whose MCP servers this device can change now: those it owns, connected.
    var mcpEditable: [Machine] { mcpMachines.filter { $0.role == .owner && $0.connection == .connected } }
}

/// The removals and copies both MCP lists offer, each stated in full before it runs.
@MainActor struct McpChanges {
    let fleet: Fleet
    let lists: McpServerLists

    /// Removing the server `server` from `machines`.
    func removal(_ server: McpServerSettings, from machines: [Machine]) -> DestructiveAction {
        let lost = switch server.transport {
        case .stdio: "Its command, arguments, environment and secret names are deleted."
        case .http, .sse: "Its URL and headers are deleted."
        }
        return DestructiveAction(
            verb: "Remove", object: "MCP server", identity: server.name, scope: scope(machines),
            consequences: ["Sessions there stop getting it the next time their agent starts."], recovery: nil,
            irreversible: "\(lost) To use it there again, you have to add it again."
        ) {
            var failures: [String] = []
            for machine in machines {
                do {
                    try await lists.change(on: machine.hostId) { $0.filter { $0.name != server.name } }
                } catch {
                    failures.append("\(machine.name): \(describe(error))")
                    await lists.reload(machine.hostId)
                }
            }
            return failures.isEmpty ? nil : failures.joined(separator: "\n")
        }
    }

    /// Copying `server` from `source` to `machines`: nil when none of them has a server of its
    /// name, so it copies now; else the replacement to confirm.
    func copy(_ server: McpServerSettings, from source: String, to machines: [Machine]) -> DestructiveAction? {
        let taken = machines.filter { lists.servers(on: $0.hostId)?.contains { $0.name == server.name } == true }
        guard !taken.isEmpty else {
            Task { await copyNow(server, to: machines) }
            return nil
        }
        return DestructiveAction(
            verb: "Replace", object: "MCP server", identity: server.name, scope: scope(taken), preposition: "on",
            consequences: ["Its settings there are overwritten with \(source)'s."], recovery: nil,
            irreversible: "Its old settings there are gone. To use them again, you have to enter them again."
        ) {
            await copyNow(server, to: machines)
            return nil
        }
    }

    private func copyNow(_ server: McpServerSettings, to machines: [Machine]) async {
        let failures = await lists.add([server], to: machines.map(\.hostId))
        if let failure = failures.first {
            let name = machines.first { $0.hostId == failure.key }?.name ?? failure.key
            fleet.toast = Toast(text: "Could not copy \(server.name) to \(name)", detail: failure.value, failed: true)
        } else {
            fleet.toast = Toast(text: "Copied \(server.name) to \(ListFormatter.localizedString(byJoining: machines.map(\.name)))")
        }
    }

    /// Every machine when `machines` are all this device can change, else them by name.
    private func scope(_ machines: [Machine]) -> Scope {
        if machines.count > 1 && Set(machines.map(\.hostId)) == Set(fleet.mcpEditable.map(\.hostId)) { return .allMachines }
        return .machine(ListFormatter.localizedString(byJoining: machines.map(\.name)))
    }
}

/// The actions over an MCP list: Paste JSON, quiet, then Add Server.
private struct McpAddButtons: View {
    let disabled: Bool
    let paste: () -> Void
    let add: () -> Void

    var body: some View {
        HStack(spacing: Space.p6) {
            Button("Paste JSON", action: paste).buttonStyle(.ghost)
            Button("Add server", systemImage: "plus", action: add).buttonStyle(.secondary)
                .accessibilityLabel("Add MCP server")
        }
        .controlSize(.small)
        .fixedSize()
        .disabled(disabled)
    }
}

/// The MCP servers on the Providers page, as a table of every machine's, a row per name: the
/// machines that have it, how it connects, and a switch that turns it on or off on all of them.
/// Its header adds one to any or all of the machines, or imports a JSON snippet.
// screen: mcp-servers
struct McpServersSection: View {
    let fleet: Fleet
    @State private var lists: McpServerLists?
    @State private var sheet: McpSheet?
    @State private var confirming: DestructiveAction?
    @State private var error: String?

    /// `lists` stands in for the machines' own, as the tests draw it.
    init(fleet: Fleet, lists: McpServerLists? = nil) {
        self.fleet = fleet
        _lists = State(initialValue: lists)
    }

    var body: some View {
        let _ = Self._logChanges()
        let machines = fleet.mcpMachines
        let editable = Set(fleet.mcpEditable.map(\.hostId))
        let table = lists.map { lists in
            McpServerTable(machines.map { (hostId: $0.hostId, name: $0.name) }, servers: lists.servers(on:))
        }
        ProvidersSection(title: "MCP servers", count: table.flatMap { $0.rows.isEmpty ? nil : $0.rows.count }) {
            McpAddButtons(disabled: editable.isEmpty) { sheet = .importJSON(targets: editable) } add: {
                sheet = .add(targets: editable)
            }
        } content: {
            if let lists, let table {
                if table.rows.isEmpty {
                    if machines.contains(where: { lists.servers(on: $0.hostId) != nil }) {
                        EmptyState(symbol: "server.rack", title: "No MCP servers",
                                   message: "Add one, or paste the JSON a server's README gives.")
                    }
                } else {
                    ViewThatFits(in: .horizontal) {
                        servers(table, editable, compact: false).frame(minWidth: ProvidersColumns.wideTable)
                        servers(table, editable, compact: true)
                    }
                }
                states(machines, lists)
            }
            if let error { Callout(.danger, title: "Could not change the MCP servers", message: error) }
        }
        .task(id: editable) {
            let lists = lists ?? McpServerLists(fleet: fleet)
            self.lists = lists
            await withTaskGroup(of: Void.self) { group in
                for hostId in editable { group.addTask { await lists.reload(hostId) } }
            }
        }
        .sheet(item: $sheet) { sheet in
            if let lists { McpSheetView(fleet: fleet, lists: lists, sheet: sheet) }
        }
        .destructiveConfirmation($confirming)
        .modifier(TmpProbe(name: "section"))
    }

    private func servers(_ table: McpServerTable, _ editable: Set<HostId>, compact: Bool) -> some View {
        SortableTable("providers.mcp", rows: table.rows, sortedBy: TableSort(column: "Server"),
                      columns: columns(editable, compact: compact), menu: { row in menu(row, editable) })
    }

    /// Server, machines, what it runs and its switch; a narrow pane keeps the server and its
    /// switch.
    private func columns(_ editable: Set<HostId>, compact: Bool) -> [SortableColumn<McpServerTable.Row>] {
        var all = [
            SortableColumn<McpServerTable.Row>("Server", value: \.name) { row in server(row, compact: compact) },
        ]
        if !compact {
            all += [
                SortableColumn("Machines", width: ProvidersColumns.machines, value: \.machines) { row in
                    Text(row.machines).font(Theme.body).foregroundStyle(Theme.secondary).lineLimit(1)
                        .help(row.places.map(\.machine).joined(separator: ", "))
                },
                SortableColumn("Runs", width: ProvidersColumns.wide, truncation: .middle,
                               value: { McpServers.target($0.transport) }) { row in
                    McpTarget(transport: row.transport)
                },
            ]
        }
        all.append(SortableColumn("On", width: compact ? 56 : ProvidersColumns.narrow, value: \.status) { row in
            status(row, editable, compact: compact)
        })
        return all
    }

    /// The server's name, which opens it to edit on its first machine; its project when it is
    /// one project's, and on a narrow pane how it connects.
    private func server(_ row: McpServerTable.Row, compact: Bool) -> some View {
        let place = row.places.first
        return Button { if let place { sheet = .edit(place.hostId, place.server) } } label: {
            VStack(alignment: .leading, spacing: Space.p2) {
                HStack(spacing: Space.p6) {
                    Text(row.name).font(Theme.label).foregroundStyle(row.enabled ? Theme.text : Theme.tertiary).lineLimit(1)
                    if let project = place?.server.project {
                        Badge(projectName(project, on: place?.hostId), symbol: "folder")
                    }
                }
                if compact {
                    Text("\(McpKind(row.transport).title) · \(row.machines)").font(Theme.meta)
                        .foregroundStyle(Theme.secondary).lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("mcp-server-\(row.name)")
    }

    /// A switch that turns the server on or off on every machine that has it, and where it is
    /// off when only some have it off.
    private func status(_ row: McpServerTable.Row, _ editable: Set<HostId>, compact: Bool) -> some View {
        HStack(spacing: Space.p8) {
            Toggle("Enabled", isOn: Binding(get: { row.enabled }, set: { on in
                change(row) { servers in
                    servers.map { $0.name == row.name ? McpServerSettings(
                        name: $0.name, enabled: on, project: $0.project, transport: $0.transport) : $0 }
                }
            }))
            .labelsHidden()
            .toggleStyle(.settings)
            .controlSize(.small)
            .disabled(!row.places.contains { editable.contains($0.hostId) })
            .accessibilityLabel("\(row.name) enabled")
            if !compact && row.partlyOff {
                Text(row.status).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1).help(row.status)
            }
        }
    }

    /// Edit, copy to another machine, and remove from one or all, each naming its machine.
    @ViewBuilder private func menu(_ row: McpServerTable.Row, _ editable: Set<HostId>) -> some View {
        let places = row.places.filter { editable.contains($0.hostId) }
        let owned = fleet.mcpEditable.filter { machine in places.contains { $0.hostId == machine.hostId } }
        let others = fleet.mcpEditable.filter { machine in !row.places.contains { $0.hostId == machine.hostId } }
        if places.count == 1, let place = places.first {
            Button("Edit…", systemImage: "pencil") { sheet = .edit(place.hostId, place.server) }
        } else if !places.isEmpty {
            Menu("Edit on", systemImage: "pencil") {
                ForEach(places, id: \.hostId) { place in
                    Button(place.machine) { sheet = .edit(place.hostId, place.server) }
                }
            }
        }
        if let lists, !others.isEmpty, let place = places.first {
            let changes = McpChanges(fleet: fleet, lists: lists)
            Menu("Copy to machine", systemImage: "square.on.square") {
                ForEach(others, id: \.hostId) { other in
                    Button(other.name) { confirming = changes.copy(place.server, from: place.machine, to: [other]) }
                }
                if others.count > 1 {
                    Divider()
                    Button("All other machines") { confirming = changes.copy(place.server, from: place.machine, to: others) }
                }
            }
        }
        if let lists, let server = places.first?.server {
            let changes = McpChanges(fleet: fleet, lists: lists)
            Divider()
            if owned.count == 1, let machine = owned.first {
                Button("Remove from \(machine.name)…", systemImage: "trash", role: .destructive) {
                    confirming = changes.removal(server, from: [machine])
                }
            } else {
                Menu("Remove from", systemImage: "trash") {
                    ForEach(owned, id: \.hostId) { machine in
                        Button("\(machine.name)…", role: .destructive) { confirming = changes.removal(server, from: [machine]) }
                    }
                    Divider()
                    Button("All \(owned.count) machines…", role: .destructive) {
                        confirming = changes.removal(server, from: owned)
                    }
                }
            }
        }
    }

    /// Why some machines' servers are not in the table, in one quiet line; one that failed to
    /// answer says why, with a retry.
    @ViewBuilder private func states(_ machines: [Machine], _ lists: McpServerLists) -> some View {
        let asking = machines.filter { machine in
            guard machine.role == .owner && machine.connection == .connected else { return false }
            switch lists.lists[machine.hostId] {
            case nil, .asking?: return true
            default: return false
            }
        }
        let unseen = machines.compactMap { machine -> String? in
            if machine.role != .owner { return "\(machine.name) (only its owners see them)" }
            if machine.connection != .connected, lists.servers(on: machine.hostId) == nil { return "\(machine.name) (offline)" }
            return nil
        }
        if !asking.isEmpty {
            HStack(spacing: Space.p8) {
                ProgressView().controlSize(.small)
                Text("Asking \(ListFormatter.localizedString(byJoining: asking.map(\.name)))…")
                    .font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
        if !unseen.isEmpty {
            Text("Not shown: \(unseen.joined(separator: ", ")).").font(Theme.meta).foregroundStyle(Theme.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        }
        ForEach(machines, id: \.hostId) { machine in
            if case .failed(let message)? = lists.lists[machine.hostId] {
                Callout(tone: .danger, title: "\(machine.name) didn't list its MCP servers", message: message) {
                    Button("Try again") { Task { await lists.reload(machine.hostId) } }.buttonStyle(.secondary)
                }
            }
        }
    }

    private func projectName(_ project: ProjectId, on hostId: HostId?) -> String {
        fleet.machines.first { $0.hostId == hostId }?.projects.first { $0.projectId == project }?.name ?? project
    }

    /// Changes the servers on each machine that has `row`'s server and this device can change.
    private func change(_ row: McpServerTable.Row, _ body: @escaping ([McpServerSettings]) -> [McpServerSettings]) {
        guard let lists else { return }
        let editable = Set(fleet.mcpEditable.map(\.hostId))
        let hosts = row.places.map(\.hostId).filter(editable.contains)
        Task {
            error = nil
            for hostId in hosts {
                do {
                    try await lists.change(on: hostId, body)
                } catch {
                    let name = fleet.machines.first { $0.hostId == hostId }?.name ?? hostId
                    self.error = "\(name): \(describe(error))"
                    await lists.reload(hostId)
                }
            }
        }
    }
}

/// What a server runs: its program and arguments, or its URL, after how it connects.
private struct McpTarget: View {
    let transport: McpTransport

    var body: some View {
        HStack(spacing: Space.p6) {
            Text(McpKind(transport).title).font(Theme.meta).foregroundStyle(Theme.secondary).fixedSize()
            Text(McpServers.target(transport)).font(Theme.monoSmall).foregroundStyle(Theme.tertiary)
                .lineLimit(1).truncationMode(.middle)
        }
        .help(McpServers.target(transport))
    }
}

/// The MCP servers in a machine's settings.
struct McpMachineSettings: View {
    let fleet: Fleet
    let machine: Machine
    @State private var lists: McpServerLists?
    @State private var sheet: McpSheet?

    var body: some View {
        let editable = machine.role == .owner && machine.connection == .connected
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(title: "MCP servers", count: lists?.servers(on: machine.hostId)?.count) {
                if editable {
                    McpAddButtons(disabled: false) { sheet = .importJSON(targets: [machine.hostId]) } add: {
                        sheet = .add(targets: [machine.hostId])
                    }
                }
            }
            if let lists {
                SettingsGroup {
                    McpMachineServers(fleet: fleet, lists: lists, machine: machine, sheet: $sheet)
                }
            }
        }
        .onAppear { if lists == nil { lists = McpServerLists(fleet: fleet) } }
        .sheet(item: $sheet) { sheet in
            if let lists { McpSheetView(fleet: fleet, lists: lists, sheet: sheet) }
        }
    }
}

/// One machine's MCP servers: a row for each, to turn on and off, edit, copy or remove.
struct McpMachineServers: View {
    let fleet: Fleet
    let lists: McpServerLists
    let machine: Machine
    @Binding var sheet: McpSheet?
    @State private var confirming: DestructiveAction?
    @State private var error: String?

    private var owner: Bool { machine.role == .owner }
    private var connected: Bool { machine.connection == .connected }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            content
            if let error {
                Callout(.danger, title: "Could not change \(machine.name)'s MCP servers", message: error)
                    .padding(Theme.cellPadding)
            }
        }
        .task(id: owner && connected) {
            if owner && connected { await lists.reload(machine.hostId) }
        }
        .destructiveConfirmation($confirming)
    }

    @ViewBuilder private var content: some View {
        if !owner {
            note("Only \(machine.name)'s owners see its MCP servers.")
        } else if !connected, lists.servers(on: machine.hostId) == nil {
            note("\(machine.name) is offline.")
        } else {
            switch lists.lists[machine.hostId] {
            case nil, .asking?:
                HStack { ProgressView().controlSize(.small); Spacer() }
                    .padding(.horizontal, Theme.cellPadding).frame(minHeight: Theme.rowHeight)
            case .failed(let message)?:
                // A row of the group, not a callout boxed inside it: the glyph, what failed and
                // why, and the fix.
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Image(systemName: Tone.danger.symbol).foregroundStyle(Tone.danger.foreground)
                    VStack(alignment: .leading, spacing: Space.p2) {
                        Text("\(machine.name) didn't list its MCP servers").font(Theme.label).foregroundStyle(Theme.text)
                        Text(message).font(Theme.meta).foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: Space.p8)
                    Button("Try again") { Task { await lists.reload(machine.hostId) } }
                        .buttonStyle(.secondary).controlSize(.small)
                }
                .padding(Theme.cellPadding)
            case .loaded(let servers)?:
                if servers.isEmpty {
                    EmptyState(symbol: "server.rack", title: "No MCP servers",
                               message: "Every session on \(machine.name) gets the servers added here.")
                }
                ForEach(Array(servers.enumerated()), id: \.element.name) { index, server in
                    if index > 0 { RowDivider() }
                    row(server)
                }
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).font(Theme.body).foregroundStyle(Theme.tertiary)
            .padding(.horizontal, Theme.cellPadding)
            .frame(maxWidth: .infinity, minHeight: Theme.rowHeight, alignment: .leading)
    }

    private func row(_ server: McpServerSettings) -> some View {
        DataRow(title: server.name, subtitle: "\(McpKind(server.transport).title) · \(McpServers.target(server.transport))",
                open: connected ? { sheet = .edit(machine.hostId, server) } : nil) {
            if let project = server.project {
                Badge(projectName(project), symbol: "folder")
            }
            Toggle("Enabled", isOn: Binding(get: { server.enabled }, set: { on in
                change { $0.map { $0.name == server.name ? McpServerSettings(
                    name: $0.name, enabled: on, project: $0.project, transport: $0.transport) : $0 } }
            }))
            .labelsHidden()
            .toggleStyle(.settings)
            .controlSize(.small)
            .disabled(!connected)
            .accessibilityLabel("\(server.name) enabled")
        } menu: {
            menu(server)
        }
        .accessibilityIdentifier("mcp-server-\(server.name)")
    }

    @ViewBuilder private func menu(_ server: McpServerSettings) -> some View {
        let others = fleet.mcpEditable.filter { $0.hostId != machine.hostId }
        let changes = McpChanges(fleet: fleet, lists: lists)
        Button("Edit…", systemImage: "pencil") { sheet = .edit(machine.hostId, server) }
            .disabled(!connected)
        if !others.isEmpty {
            Menu("Copy to machine", systemImage: "square.on.square") {
                ForEach(others, id: \.hostId) { other in
                    Button(other.name) { confirming = changes.copy(server, from: machine.name, to: [other]) }
                }
                if others.count > 1 {
                    Divider()
                    Button("All other machines") { confirming = changes.copy(server, from: machine.name, to: others) }
                }
            }
        }
        Divider()
        Button("Remove from \(machine.name)…", systemImage: "trash", role: .destructive) {
            confirming = changes.removal(server, from: [machine])
        }
        .disabled(!connected)
    }

    private func projectName(_ project: ProjectId) -> String {
        machine.projects.first { $0.projectId == project }?.name ?? project
    }

    private func change(_ body: @escaping ([McpServerSettings]) -> [McpServerSettings]) {
        Task {
            do {
                error = nil
                try await lists.change(on: machine.hostId, body)
            } catch {
                self.error = describe(error)
                await lists.reload(machine.hostId)
            }
        }
    }
}

/// The sheet `McpSheet` names.
struct McpSheetView: View {
    let fleet: Fleet
    let lists: McpServerLists
    let sheet: McpSheet

    var body: some View {
        switch sheet {
        case .add(let targets): McpServerSheet(fleet: fleet, lists: lists, editing: nil, targets: targets)
        case .edit(let host, let server): McpServerSheet(fleet: fleet, lists: lists, editing: (host, server), targets: [host])
        case .importJSON(let targets): McpImportSheet(fleet: fleet, lists: lists, targets: targets)
        }
    }
}

/// Adds an MCP server to some of the machines, or edits one on its machine. Adding one named as a
/// server a machine has says it replaces that one, and its button says so.
struct McpServerSheet: View {
    let fleet: Fleet
    let lists: McpServerLists
    /// The machine and the server being edited; adding when nil.
    let editing: (host: HostId, server: McpServerSettings)?
    @State var targets: Set<HostId>
    @State private var draft = McpServerDraft()
    @State private var started = false
    @State private var error: String?
    @Environment(\.dismiss) private var dismiss

    private var machines: [Machine] { fleet.mcpEditable }

    /// The names the other servers on the edited machine use; adding replaces one of its name.
    private var taken: [String] {
        guard let editing else { return [] }
        return (lists.servers(on: editing.host) ?? []).map(\.name).filter { $0 != editing.server.name }
    }

    private var problem: String? {
        if editing == nil, targets.isEmpty { return "Pick at least one machine." }
        return draft.problem(taken: taken)
    }

    /// The machines adding replaces a server of the same name on.
    private var replacing: [String] {
        guard editing == nil else { return [] }
        let name = draft.server.name
        return machines.filter { targets.contains($0.hostId) }
            .filter { lists.servers(on: $0.hostId)?.contains { $0.name == name } == true }.map(\.name)
    }

    var body: some View {
        let _ = Self._logChanges()
        let machineName = editing.flatMap { editing in fleet.machines.first { $0.hostId == editing.host }?.name }
        SheetScaffold(title: editing == nil ? "Add MCP server" : "Edit \(editing?.server.name ?? "")",
                      subtitle: machineName.map { "On \($0)" } ?? "Every session on the machines gets it", height: 680,
                      hint: "Sessions get changes the next time their agent starts.") {
            McpServerForm(draft: $draft, projects: projects, adding: editing == nil)
            if editing == nil {
                FormField(label: "Machines") { McpMachinePicker(machines: machines, selection: $targets) }
            }
            if !draft.name.isEmpty || editing != nil, let problem {
                Label(problem, systemImage: "exclamationmark.circle.fill").font(Theme.meta).foregroundStyle(Theme.danger)
            } else if !replacing.isEmpty {
                Callout(.warning, title: "Replaces \(draft.server.name) on \(ListFormatter.localizedString(byJoining: replacing))",
                        message: "Its settings there are overwritten with these.")
            }
            if let error {
                Callout(.danger, title: "Could not save \(draft.server.name)", message: error)
                    .accessibilityIdentifier("mcp-error")
            }
        } footer: {
            Spacer()
            ActionButton(title: saveTitle, style: .primary) { await save() }
                .frame(maxWidth: 260)
                .disabled(problem != nil)
        }
        .onAppear {
            guard !started else { return }
            started = true
            if let editing { draft = McpServerDraft(editing.server) }
        }
        .task { for host in targets where lists.servers(on: host) == nil { await lists.reload(host) } }
        .modifier(TmpProbe(name: "form"))
    }

    private var saveTitle: String {
        if editing != nil { return "Save" }
        if !replacing.isEmpty { return targets.count == 1 ? "Replace server" : "Add and replace" }
        return targets.count > 1 ? "Add to \(targets.count) machines" : "Add server"
    }

    /// The projects of the machines it goes to, by id.
    private var projects: [Project] {
        var seen = Set<ProjectId>()
        return machines.filter { targets.contains($0.hostId) }.flatMap(\.projects)
            .filter { seen.insert($0.projectId).inserted }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }

    private func save() async {
        guard problem == nil else { return }
        error = nil
        let server = draft.server
        if let editing {
            do {
                try await lists.change(on: editing.host) { current in
                    guard let index = current.firstIndex(where: { $0.name == editing.server.name }) else {
                        return current + [server]
                    }
                    var next = current
                    next[index] = server
                    return next
                }
                dismiss()
            } catch {
                self.error = describe(error)
            }
            return
        }
        let order = machines.filter { targets.contains($0.hostId) }
        let failures = await lists.add([server], to: order.map(\.hostId))
        if failures.isEmpty {
            dismiss()
        } else {
            // The machines that took it are done: only the others stay picked, to try again.
            targets = Set(failures.keys)
            error = order.compactMap { machine in failures[machine.hostId].map { "\(machine.name): \($0)" } }
                .joined(separator: "\n")
        }
    }
}

/// An MCP server's fields: its name, how it connects and that way's own, its project, and,
/// when editing, whether it is on.
struct McpServerForm: View {
    @Binding var draft: McpServerDraft
    let projects: [Project]
    /// A new server is on; only an edited one shows the switch.
    var adding = false

    var body: some View {
        FormField(label: "Name", help: "Letters, digits, - and _.") {
            TextInput(placeholder: "github", text: $draft.name, mono: true)
                .accessibilityIdentifier("mcp-name")
        }
        FormField(label: "Connects by") {
            ChoiceChips(options: [(McpKind.stdio, "Command", "Runs a program"),
                                  (McpKind.http, "HTTP", "Streamable HTTP"),
                                  (McpKind.sse, "SSE", "HTTP with events")],
                        selection: $draft.kind)
        }
        switch draft.kind {
        case .stdio:
            FormField(label: "Command", help: "A name on the machine's PATH, or a path.") {
                TextInput(placeholder: "npx", text: $draft.command, mono: true)
                    .accessibilityIdentifier("mcp-command")
            }
            FormField(label: "Arguments", help: "One per line.", optional: true) {
                TextInput(placeholder: "-y\n@modelcontextprotocol/server-github", text: $draft.args, mono: true, lines: 2...6)
            }
            FormField(label: "Environment", optional: true) {
                McpPairsEditor(pairs: $draft.env, keyPlaceholder: "NAME", valuePlaceholder: "value", masked: false)
            }
            FormField(label: "Hub secrets", help: "Passed as environment variables. Keep tokens here, not above.",
                      optional: true) {
                McpSecretsEditor(secrets: $draft.secrets)
            }
        case .http, .sse:
            FormField(label: "URL") {
                TextInput(placeholder: draft.kind == .sse ? "https://mcp.example.com/sse" : "https://mcp.example.com/mcp",
                          text: $draft.url, mono: true)
                    .accessibilityIdentifier("mcp-url")
            }
            FormField(label: "Headers", optional: true) {
                McpPairsEditor(pairs: $draft.headers, keyPlaceholder: "Authorization", valuePlaceholder: "Bearer …",
                               masked: true)
            }
        }
        FormField(label: "Sessions") {
            Picker("Sessions", selection: $draft.project) {
                Text("Every session").tag(ProjectId?.none)
                ForEach(projects, id: \.projectId) { project in
                    Text("\(project.name)'s sessions").tag(ProjectId?.some(project.projectId))
                }
                if let project = draft.project, !projects.contains(where: { $0.projectId == project }) {
                    Text(project).tag(ProjectId?.some(project))
                }
            }
            .labelsHidden()
            .pickerStyle(.menu)
            .fixedSize()
        }
        if !adding {
            Toggle("On", isOn: $draft.enabled)
                .toggleStyle(.settings)
                .font(Theme.label)
                .foregroundStyle(Theme.text)
        }
    }
}

/// Lines of a key and a value, to add and remove; `masked` types the values hidden until shown.
/// On a phone the value goes under its key, so neither is cut short.
struct McpPairsEditor: View {
    @Binding var pairs: [McpPair]
    let keyPlaceholder: String
    let valuePlaceholder: String
    let masked: Bool
    @State private var shown: Set<UUID> = []

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            ForEach($pairs) { $pair in
                #if os(iOS)
                VStack(spacing: Space.p6) {
                    HStack(spacing: Space.p8) {
                        key($pair)
                        remove(pair)
                    }
                    HStack(spacing: Space.p8) {
                        value($pair)
                        reveal(pair)
                    }
                }
                #else
                HStack(spacing: Space.p8) {
                    key($pair).frame(width: 170)
                    value($pair)
                    reveal(pair)
                    remove(pair)
                }
                #endif
            }
            Button(pairs.isEmpty ? "Add" : "Add another", systemImage: "plus") { pairs.append(McpPair()) }
                .buttonStyle(.ghost).controlSize(.small).fixedSize()
        }
    }

    private func key(_ pair: Binding<McpPair>) -> some View {
        TextInput(placeholder: keyPlaceholder, text: pair.key, mono: true)
    }

    private func value(_ pair: Binding<McpPair>) -> some View {
        TextInput(placeholder: valuePlaceholder, text: pair.value, mono: true,
                  secure: masked && !shown.contains(pair.wrappedValue.id))
            .accessibilityLabel("\(pair.wrappedValue.key) value")
    }

    @ViewBuilder private func reveal(_ pair: McpPair) -> some View {
        if masked {
            let visible = shown.contains(pair.id)
            IconButton(symbol: visible ? "eye.slash" : "eye", help: visible ? "Hide" : "Show") {
                if visible { shown.remove(pair.id) } else { shown.insert(pair.id) }
            }
        }
    }

    private func remove(_ pair: McpPair) -> some View {
        IconButton(symbol: "minus.circle", help: "Remove \(pair.key.isEmpty ? "line" : pair.key)") {
            pairs.removeAll { $0.id == pair.id }
        }
    }
}

/// The hub secrets a stdio server gets, as `NAME` or `set/NAME`.
struct McpSecretsEditor: View {
    @Binding var secrets: [String]
    @State private var new = ""

    private var valid: Bool {
        let name = new.trimmingCharacters(in: .whitespaces)
        return McpServers.isValidSecretRef(name) && !secrets.contains(name)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            if !secrets.isEmpty {
                FlowLayout(spacing: Space.p6) {
                    ForEach(secrets, id: \.self) { secret in
                        HStack(spacing: Space.p2) {
                            Badge(secret, symbol: "key")
                            IconButton(symbol: "xmark", help: "Remove \(secret)") { secrets.removeAll { $0 == secret } }
                                .controlSize(.small)
                        }
                    }
                }
            }
            HStack(spacing: Space.p8) {
                TextInput(placeholder: "GITHUB_TOKEN or set/NAME", text: $new, mono: true)
                    .onSubmit(add)
                Button("Add", systemImage: "plus", action: add).buttonStyle(.secondary).fixedSize().disabled(!valid)
            }
            if !new.isEmpty, !valid {
                Text(secrets.contains(new.trimmingCharacters(in: .whitespaces)) ? "Listed already."
                     : "NAME in capitals, digits and underscores, or set/NAME.")
                    .font(Theme.meta).foregroundStyle(Theme.danger)
            }
        }
    }

    private func add() {
        guard valid else { return }
        secrets.append(new.trimmingCharacters(in: .whitespaces))
        new = ""
    }
}

/// Machines to pick, any number of them, and all at once.
struct McpMachinePicker: View {
    let machines: [Machine]
    @Binding var selection: Set<HostId>

    var body: some View {
        FlowLayout(spacing: Space.p8) {
            if machines.count > 1 {
                let all = selection == Set(machines.map(\.hostId))
                chip("All machines", selected: all) { selection = all ? [] : Set(machines.map(\.hostId)) }
            }
            ForEach(machines, id: \.hostId) { machine in
                let selected = selection.contains(machine.hostId)
                chip(machine.name, selected: selected) {
                    if selected { selection.remove(machine.hostId) } else { selection.insert(machine.hostId) }
                }
            }
        }
    }

    private func chip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: Space.p6) {
                Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(selected ? Theme.accent : Theme.tertiary)
                Text(title).font(Theme.label)
            }
            .foregroundStyle(Theme.text)
            .padding(.horizontal, Space.p12)
            .frame(minHeight: ControlHeight.md)
            .selectionFill(in: .rect(cornerRadius: Radius.md), selected: selected)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Imports the `mcpServers` JSON a server's README or Claude Desktop's config gives, onto some
/// of the machines; one named as a server a machine has replaces it, as the sheet says.
struct McpImportSheet: View {
    let fleet: Fleet
    let lists: McpServerLists
    @State var targets: Set<HostId>
    @State private var text = ""
    @State private var error: String?
    @Environment(\.dismiss) private var dismiss

    private var machines: [Machine] { fleet.mcpEditable }

    private var parsed: Result<[McpServerSettings], McpImport.Failure> {
        Result { try McpImport.parse(text) }.mapError { $0 as? McpImport.Failure ?? McpImport.Failure(message: describe($0)) }
    }

    var body: some View {
        let parsed = parsed
        let servers = (try? parsed.get()) ?? []
        let replaced = replacements(servers)
        SheetScaffold(title: "Import MCP servers", subtitle: "From a README or Claude Desktop’s config", height: 680,
                      hint: "Entries with a `url` are HTTP unless their `type` says `sse`.") {
            FormField(label: "JSON", error: text.isEmpty ? "" : failure(parsed)) {
                TextInput(placeholder: "{\n  \"mcpServers\": { … }\n}", text: $text, mono: true, lines: 6...14)
                    .accessibilityIdentifier("mcp-json")
            }
            Button("Paste from clipboard", systemImage: "doc.on.clipboard") {
                if let pasted = Clipboard.string { text = pasted }
            }
            .buttonStyle(.ghost).controlSize(.small).fixedSize()
            if !servers.isEmpty { preview(servers, replaced) }
            FormField(label: "Machines") { McpMachinePicker(machines: machines, selection: $targets) }
            if !replaced.isEmpty {
                Callout(.warning, title: replaced.count == 1 ? "Replaces 1 server" : "Replaces \(replaced.count) servers",
                        message: replaced.map { "\($0.name) on \($0.on)" }.joined(separator: ", ")
                            + (replaced.count == 1 ? " is" : " are") + " overwritten.")
            }
            if let error {
                Callout(.danger, title: "Could not import", message: error)
                    .accessibilityIdentifier("mcp-error")
            }
        } footer: {
            Spacer()
            let count = servers.count
            ActionButton(title: count == 0 ? "Import" : count == 1 ? "Import 1 server" : "Import \(count) servers",
                         style: .primary) { await save() }
                .frame(maxWidth: 240)
                .disabled(count == 0 || targets.isEmpty)
        }
        .task { for host in targets where lists.servers(on: host) == nil { await lists.reload(host) } }
    }

    private func failure(_ parsed: Result<[McpServerSettings], McpImport.Failure>) -> String {
        if case .failure(let failure) = parsed { failure.message } else { "" }
    }

    /// The servers of `servers` that a picked machine has already, with the machines.
    private func replacements(_ servers: [McpServerSettings]) -> [(name: String, on: String)] {
        servers.compactMap { server in
            let on = machines.filter { targets.contains($0.hostId) }
                .filter { lists.servers(on: $0.hostId)?.contains { $0.name == server.name } == true }
            return on.isEmpty ? nil : (server.name, ListFormatter.localizedString(byJoining: on.map(\.name)))
        }
    }

    private func preview(_ servers: [McpServerSettings], _ replaced: [(name: String, on: String)]) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(servers.count == 1 ? "1 server" : "\(servers.count) servers")
            SettingsGroup {
                ForEach(Array(servers.enumerated()), id: \.element.name) { index, server in
                    if index > 0 { RowDivider() }
                    DataRow(title: server.name,
                            subtitle: "\(McpKind(server.transport).title) · \(McpServers.target(server.transport))") {
                        if replaced.contains(where: { $0.name == server.name }) {
                            Badge("Replaces", tone: .warning)
                        }
                    }
                }
            }
        }
    }

    private func save() async {
        guard case .success(let servers) = parsed else { return }
        error = nil
        let order = machines.filter { targets.contains($0.hostId) }
        let failures = await lists.add(servers, to: order.map(\.hostId))
        if failures.isEmpty {
            dismiss()
        } else {
            targets = Set(failures.keys)
            error = order.compactMap { machine in failures[machine.hostId].map { "\(machine.name): \($0)" } }
                .joined(separator: "\n")
        }
    }
}

/// Throwaway: says when a view comes, goes, and is another one than before.
struct TmpProbe: ViewModifier {
    static let log = Logger(subsystem: "sh.herder.tmp", category: "probe")
    let name: String
    @State private var id = UUID()
    func body(content: Content) -> some View {
        content
            .onAppear { Self.log.notice("\(name, privacy: .public) appear \(id.uuidString.prefix(6), privacy: .public)") }
            .onDisappear { Self.log.notice("\(name, privacy: .public) disappear \(id.uuidString.prefix(6), privacy: .public)") }
    }
}
