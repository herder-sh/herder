import Herder
import SwiftUI

// A project's areas (docs/specs/agent-todos.md, "Project areas"): the parts of a project, like
// Support or Bugs, each a lane of the board. A sheet on the Mac, pushed pages on iPhone: a plain
// list with counts, dragged to reorder, and Add area; an area's page with its name, the Default
// area switch, the Basecamp to-do lists and Jira components and labels whose new items go into
// it, and Archive area. Only the hub's owners change them; members read them.

extension AreaKey: Identifiable {
    var id: Self { self }
}

/// Where the areas screens are: a project's list, one area, or adding a link to one.
enum AreaRoute: Hashable {
    case list(AreaKey)
    case area(AreaKey, AreaId)
    case addLink(AreaKey, AreaId)

    var key: AreaKey {
        switch self {
        case .list(let key), .area(let key, _), .addLink(let key, _): key
        }
    }
}

/// What the areas screens say.
enum AreaWords {
    static let intro = "Areas are the parts of a project, like Support or Bugs. Each gets its own lane on the board."

    /// A link's row: "Basecamp to-do list — Design", "Jira label — ui".
    static func link(_ link: AreaLink, listName: (String) -> String?) -> String {
        switch link {
        case .basecampList(let id): "Basecamp to-do list — \(listName(id) ?? id)"
        case .jiraComponent(let name): "Jira component — \(name)"
        case .jiraLabel(let name): "Jira label — \(name)"
        }
    }

    /// Where an area goes when dropped on `target`: that area's place in the hub's whole list,
    /// archived areas included, as the hub counts positions.
    static func position(of target: AreaId, in areas: [ProjectArea]) -> UInt32? {
        areas.firstIndex { $0.areaId == target }.map(UInt32.init)
    }
}

/// The areas on the Mac: a sheet that moves between the list, an area and adding a link with
/// its own back button, so no menu or panel opens over its content.
struct AreasSheet: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    let key: AreaKey
    @State private var path: [AreaRoute] = []
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let route = path.last ?? .list(key)
        VStack(spacing: 0) {
            HStack(spacing: Space.p8) {
                if !path.isEmpty {
                    IconButton(symbol: "chevron.left", help: "Back") { path.removeLast() }
                }
                Text(title(route)).font(Theme.heading).foregroundStyle(Theme.text)
                Spacer(minLength: 0)
                Button("Done") { dismiss() }
                    .buttonStyle(.secondary)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(Space.p20)
            ScrollView {
                AreaScreen(fleet: fleet, model: model, route: route) { path.append($0) } back: { _ in _ = path.popLast() }
                    .padding(.horizontal, Space.p20)
                    .padding(.bottom, Space.p20)
            }
        }
        .layer(.sheet)
        #if os(macOS)
        .frame(width: 520, height: 560)
        #endif
        .forcedColorScheme()
    }

    private func title(_ route: AreaRoute) -> String {
        AreaScreen.title(route, model: model, projectName: fleet.projectName)
    }
}

/// An areas screen by its route, as the Mac's sheet and the iPhone's pages show it.
struct AreaScreen: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    let route: AreaRoute
    let open: (AreaRoute) -> Void
    let back: (AreaRoute) -> Void

    static func title(_ route: AreaRoute, model: FleetTasks, projectName: (ProjectId) -> String) -> String {
        switch route {
        case .list(let key): "Areas in \(projectName(key.projectId))"
        case .area(let key, let id): model.areas[key]?.first { $0.areaId == id }?.name ?? "Area"
        case .addLink: "Add a list, component or label"
        }
    }

    var body: some View {
        switch route {
        case .list(let key): AreasList(fleet: fleet, model: model, key: key, open: open)
        case .area(let key, let id): AreaPage(fleet: fleet, model: model, key: key, areaId: id, open: open) { back(route) }
        case .addLink(let key, let id): AreaLinkPage(fleet: fleet, model: model, key: key, areaId: id) { back(route) }
        }
    }
}

/// A project's areas: the sentence that says what they are, then each with its count, dragged to
/// reorder, opening its page; Add area; the archived ones, with Restore.
// screen: project-areas
struct AreasList: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    let key: AreaKey
    let open: (AreaRoute) -> Void
    @State private var adding = false
    @State private var refusal: String?

    var body: some View {
        let areas = model.areas[key] ?? []
        let live = areas.filter { !$0.archived }
        let archived = areas.filter(\.archived)
        let owner = fleet.owns(hub: key.hub)
        let counts = TaskBoard.areaCounts(TaskBoard(TaskLookup(fleet: fleet, model: model).cards, projectId: key.projectId,
                                                    areaId: nil, query: "").cards)
        VStack(alignment: .leading, spacing: Space.p16) {
            Text(AreaWords.intro).font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let refusal { Callout(.danger, title: refusal) }
            SettingsGroup {
                if live.isEmpty { EmptyRow(text: "No areas yet") }
                ForEach(Array(live.enumerated()), id: \.element.areaId) { index, area in
                    if index > 0 { RowDivider() }
                    row(area, count: counts[area.areaId] ?? 0, owner: owner)
                        .draggable(area.areaId)
                        .dropDestination(for: String.self) { dropped, _ in
                            guard owner, let moved = dropped.first, moved != area.areaId,
                                  let position = AreaWords.position(of: area.areaId, in: areas) else { return false }
                            change(.move(areaId: moved, position: position))
                            return true
                        }
                }
                if owner {
                    RowDivider()
                    AddRow(title: "Add area") { adding = true }
                        .accessibilityIdentifier("areas-add")
                }
            }
            if !archived.isEmpty {
                SettingsList(title: "Archived") {
                    ForEach(Array(archived.enumerated()), id: \.element.areaId) { index, area in
                        if index > 0 { RowDivider() }
                        HStack {
                            Text(area.name).font(Theme.label).foregroundStyle(Theme.secondary)
                            Spacer()
                            if owner {
                                Button("Restore") { change(.restore(areaId: area.areaId)) }
                                    .buttonStyle(.secondary).controlSize(.small)
                            }
                        }
                        .padding(.horizontal, Theme.cellPadding)
                        .frame(minHeight: Theme.rowHeight)
                    }
                }
            }
            if !owner {
                Text("Only an owner of the hub changes areas.").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
        .sheet(isPresented: $adding) {
            NewAreaSheet(model: model, key: key, send: fleet.taskSend)
        }
    }

    private func row(_ area: ProjectArea, count: Int, owner: Bool) -> some View {
        Button { open(.area(key, area.areaId)) } label: {
            HStack(spacing: Space.p8) {
                if owner {
                    Image(systemName: "line.3.horizontal").foregroundStyle(Theme.tertiary)
                        .accessibilityLabel("Drag to reorder")
                }
                Text(area.name).font(Theme.label).foregroundStyle(Theme.text)
                if area.default { Text("Default").font(Theme.meta).foregroundStyle(Theme.tertiary) }
                Spacer(minLength: Space.p8)
                Text("\(count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                Image(systemName: "chevron.right").font(Theme.caption).foregroundStyle(Theme.tertiary)
            }
            .padding(.horizontal, Theme.cellPadding)
            .frame(minHeight: Theme.rowHeight)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("area-\(area.name)")
    }

    private func change(_ change: ProjectAreaChange) {
        Task {
            do {
                try await model.change(key, change, send: fleet.taskSend)
                refusal = nil
            } catch {
                refusal = TaskWords.failed("change the areas", why: describe(error))
            }
        }
    }
}

/// An area's page: its name, the Default area switch, the lists, components and labels whose
/// new items go into it, and Archive area. Read-only for members.
// screen: area-page
struct AreaPage: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    let key: AreaKey
    let areaId: AreaId
    let open: (AreaRoute) -> Void
    let gone: () -> Void
    @State private var name = ""
    @State private var refusal: String?
    @State private var archiving: DestructiveAction?
    @State private var lists: [String: String] = [:]

    var body: some View {
        let area = model.areas[key]?.first { $0.areaId == areaId }
        let owner = fleet.owns(hub: key.hub)
        VStack(alignment: .leading, spacing: Space.p20) {
            if let refusal { Callout(.danger, title: refusal) }
            if let area {
                SettingsGroup {
                    SettingRow(label: "Name") {
                        TextField("Name", text: $name)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(Theme.body)
                            .foregroundStyle(Theme.text)
                            .disabled(!owner)
                            .onSubmit { rename(area) }
                            .accessibilityIdentifier("area-name")
                    }
                    RowDivider()
                    SwitchRow(title: "Default area",
                              detail: "Items no list, component or label sends elsewhere go here.",
                              isOn: Binding(get: { area.default }, set: { on in
                                  if on { change(.setDefault(areaId: areaId)) }
                              }))
                        .disabled(!owner || area.default)
                }
                VStack(alignment: .leading, spacing: Space.p8) {
                    Text("New items from these go into \(area.name):").font(Theme.title).foregroundStyle(Theme.text)
                    SettingsGroup {
                        ForEach(Array(area.links.enumerated()), id: \.offset) { index, link in
                            if index > 0 { RowDivider() }
                            HStack {
                                Text(AreaWords.link(link) { lists[$0] }).font(Theme.body).foregroundStyle(Theme.text)
                                Spacer()
                                if owner {
                                    IconButton(symbol: "minus.circle", help: "Remove") {
                                        change(.setLinks(areaId: areaId, links: area.links.enumerated().filter { $0.offset != index }.map(\.element)))
                                    }
                                }
                            }
                            .padding(.horizontal, Theme.cellPadding)
                            .frame(minHeight: Theme.rowHeight)
                        }
                        if area.links.isEmpty && !owner { EmptyRow(text: "None") }
                        if owner {
                            if !area.links.isEmpty { RowDivider() }
                            AddRow(title: "Add a list, component or label") { open(.addLink(key, areaId)) }
                                .accessibilityIdentifier("area-add-link")
                        }
                    }
                }
                if owner {
                    // The default goes only as the last area: another takes it over first.
                    let others = (model.areas[key] ?? []).contains { !$0.archived && $0.areaId != area.areaId }
                    let held = area.default && others
                    SettingsGroup {
                        Button { archiving = archive(area) } label: {
                            Text("Archive area").font(Theme.label).foregroundStyle(Theme.danger)
                                .padding(.horizontal, Theme.cellPadding)
                                .frame(maxWidth: .infinity, minHeight: Theme.rowHeight, alignment: .leading)
                                .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .disabled(held)
                        .opacity(held ? 0.4 : 1)
                        .accessibilityIdentifier("area-archive")
                    }
                    Text(held ? "Make another area the default before archiving this one." : "Its tasks move to the default area.")
                        .font(Theme.meta)
                        .foregroundStyle(Theme.secondary)
                }
            } else {
                EmptyRow(text: "This area is gone").surface()
            }
        }
        .onAppear { name = area?.name ?? "" }
        .task(id: key.hub) { lists = await basecampLists() }
        .destructiveConfirmation($archiving)
    }

    /// The names of the Basecamp to-do lists the hub can read, by id.
    private func basecampLists() async -> [String: String] {
        guard case .trackerProjects(let projects)? = try? await fleet.taskSend(key.hub, .listTrackerProjects(tracker: .basecamp))
        else { return [:] }
        return Dictionary(projects.flatMap(\.lists).map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a })
    }

    private func archive(_ area: ProjectArea) -> DestructiveAction {
        let fallback = model.areas[key]?.first { $0.default && $0.areaId != area.areaId && !$0.archived }
        return DestructiveAction(
            verb: "Archive", object: "area", identity: area.name, scope: .hub(fleet.machines.first { $0.hostId == key.hub }?.name ?? ""),
            consequences: [fallback.map { "Its tasks move to \($0.name)." } ?? "Its tasks are left in no area.",
                           "Its lane leaves the board."],
            recovery: "Restore it from the archived areas; its tasks stay where they moved.") {
            do {
                try await model.change(key, .archive(areaId: area.areaId), send: fleet.taskSend)
                gone()
                return nil
            } catch {
                return describe(error)
            }
        }
    }

    private func rename(_ area: ProjectArea) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != area.name else { name = area.name; return }
        change(.rename(areaId: area.areaId, name: trimmed))
    }

    private func change(_ change: ProjectAreaChange) {
        Task {
            do {
                try await model.change(key, change, send: fleet.taskSend)
                refusal = nil
            } catch {
                refusal = TaskWords.failed("change the area", why: describe(error))
            }
        }
    }
}

/// Adds a link to an area: a Basecamp to-do list the hub reads, or a Jira component or label
/// by name.
// screen: area-link
struct AreaLinkPage: View {
    enum Kind: String, CaseIterable, Identifiable {
        case basecamp, component, label
        var id: Self { self }
        var title: String {
            switch self {
            case .basecamp: "Basecamp to-do list"
            case .component: "Jira component"
            case .label: "Jira label"
            }
        }
    }

    let fleet: Fleet
    var model = FleetTasks.shared
    let key: AreaKey
    let areaId: AreaId
    let done: () -> Void
    @State private var kind = Kind.basecamp
    @State private var name = ""
    @State private var projects: Load<[TrackerProject]> = .asking
    @State private var refusal: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            Picker("Kind", selection: $kind) {
                ForEach(Kind.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            if let refusal { Callout(.danger, title: refusal) }
            switch kind {
            case .basecamp: basecamp
            case .component, .label:
                FormField(label: kind == .component ? "Component" : "Label",
                          help: "As Jira spells it; new issues with it go into this area.") {
                    TextInput(placeholder: kind == .component ? "Frontend" : "ui", text: $name)
                }
                HStack {
                    Spacer()
                    Button("Add") {
                        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
                        add(kind == .component ? .jiraComponent(name: trimmed) : .jiraLabel(name: trimmed))
                    }
                    .buttonStyle(.primary)
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .task(id: key.hub) {
            do {
                guard case .trackerProjects(let listed) = try await fleet.taskSend(key.hub, .listTrackerProjects(tracker: .basecamp)) else {
                    throw HerderError.Local(detail: "the hub listed no Basecamp projects")
                }
                projects = .loaded(listed)
            } catch {
                projects = .failed(describe(error))
            }
        }
    }

    @ViewBuilder private var basecamp: some View {
        switch projects {
        case .asking:
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: 80)
        case .failed(let why):
            Callout(.danger, title: "Couldn’t list the Basecamp to-do lists", message: why)
        case .loaded(let listed):
            ForEach(listed.filter { !$0.lists.isEmpty }, id: \.id) { project in
                SettingsList(title: project.name) {
                    ForEach(Array(project.lists.enumerated()), id: \.element.id) { index, list in
                        if index > 0 { RowDivider() }
                        Button { add(.basecampList(listId: list.id)) } label: {
                            Text(list.name).font(Theme.label).foregroundStyle(Theme.text)
                                .padding(.horizontal, Theme.cellPadding)
                                .frame(maxWidth: .infinity, minHeight: Theme.rowHeight, alignment: .leading)
                                .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            if listed.allSatisfy(\.lists.isEmpty) { EmptyRow(text: "No Basecamp to-do lists on this hub").surface() }
        }
    }

    private func add(_ link: AreaLink) {
        let links = (model.areas[key]?.first { $0.areaId == areaId }?.links ?? []) + [link]
        Task {
            do {
                try await model.change(key, .setLinks(areaId: areaId, links: links), send: fleet.taskSend)
                done()
            } catch {
                refusal = TaskWords.failed("add it", why: describe(error))
            }
        }
    }
}

/// Adds an area to a project: its name.
// screen: area-new
struct NewAreaSheet: View {
    var model = FleetTasks.shared
    let key: AreaKey
    let send: FleetTasks.Send
    @State private var name = ""
    @State private var refusal = ""
    @State private var adding = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SheetScaffold(title: "New area", height: 260) {
            FormField(label: "Name", help: refusal.isEmpty ? "Like Support or Bugs: a lane on the board." : "",
                      error: refusal) {
                TextInput(placeholder: "Support", text: $name)
            }
        } footer: {
            Spacer()
            Button("Cancel") { dismiss() }.buttonStyle(.secondary)
            Button("Add area") { add() }
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(adding || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private func add() {
        adding = true
        Task {
            defer { adding = false }
            do {
                try await model.change(key, .add(name: name.trimmingCharacters(in: .whitespacesAndNewlines)), send: send)
                dismiss()
            } catch {
                refusal = TaskWords.sentence(describe(error))
            }
        }
    }
}

/// An areas screen pushed on iPhone.
struct TaskAreasPage: View {
    let fleet: Fleet
    let route: AreaRoute
    @Environment(\.pages) private var pages

    var body: some View {
        ScrollView {
            AreaScreen(fleet: fleet, route: route) { pages.open(.taskAreas($0)) } back: { _ in pages.close() }
                .padding(Theme.margin)
        }
        .background(.ground)
        .navigationTitle(AreaScreen.title(route, model: .shared, projectName: fleet.projectName))
    }
}
