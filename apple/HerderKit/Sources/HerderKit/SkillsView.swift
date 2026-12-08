import Herder
import SwiftUI
import UniformTypeIdentifiers

/// The Skills page's tabs.
enum SkillsTab: String, Hashable, CaseIterable {
    case library, account, project

    var title: String {
        switch self {
        case .library: "Library"
        case .account: "Accounts"
        case .project: "Projects"
        }
    }

    /// What the tab lists, for its ⓘ.
    var about: String {
        switch self {
        case .library:
            "Every machine keeps the library and gives the skills it has on to the agents it runs. A switch turns a skill on or off on one machine."
        case .account:
            "The skills in each account's own folder, such as ~/.claude/skills. Change them with that account's CLI."
        case .project:
            "The skills a project checks in to .claude/skills or .agents/skills. They show once one of its sessions runs."
        }
    }
}

/// Skills, in three tabs. **Library**: every skill with the providers it reaches and a switch
/// per machine, then one line on how the machines' copies of the library stand. **Accounts**:
/// the skills in each account's own folder. **Projects**: the skills checked in to a project.
/// Owners add, import, replace and delete skills (`SkillActions`) and sync the library through a
/// git repository; members only look.
// screen: skills
struct SkillsView: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    /// The session open beside the screen, whose project's skills the Projects tab shows first.
    var session: SessionKey?

    var body: some View {
        ScrollView {
            SkillsPage(fleet: fleet, sheet: $sheet, session: session)
                .pageColumn()
        }
        .background(.ground)
        .navigationTitle("Skills")
        .toolbar {
            #if os(iOS)
            SkillActions(fleet: fleet, sheet: $sheet)
            #endif
        }
        .refreshable { await SkillActions.pull(fleet) }
    }
}

/// What `SkillsView` scrolls: the tabs and the one shown.
struct SkillsPage: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    var session: SessionKey?
    @State private var tab = SkillsTab.library
    @State private var removal: DestructiveAction?
    @State private var syncing = false
    @State private var repoURL = ""
    @State private var projectId: ProjectId?

    var body: some View {
        let library = SkillLibrary(fleet.machines)
        VStack(alignment: .leading, spacing: Space.p16) {
            HStack(spacing: Space.p8) {
                Picker("Skills", selection: $tab) {
                    ForEach(SkillsTab.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .accessibilityIdentifier("skills-tabs")
                InfoButton(text: tab.about)
                Spacer(minLength: 0)
            }
            switch tab {
            case .library: libraryTab(library)
            case .account: accountTab(AccountSkillList.all(fleet.machines))
            case .project: projectTab(ProjectSkills.all(fleet.liveMachines))
            }
        }
        .destructiveConfirmation($removal)
    }

    // MARK: Library

    @ViewBuilder private func libraryTab(_ library: SkillLibrary) -> some View {
        if library.checkouts.isEmpty {
            EmptyState(symbol: "desktopcomputer", title: "No machine yet",
                       message: "Skills live on your machines. Add one to start a library.")
        } else {
            if library.skills.isEmpty {
                EmptyState(symbol: "book.closed", title: "No skills yet",
                           message: library.writer == nil ? "A machine's owner adds them."
                                                          : "Write one, or import a folder or a git repository.") {
                    if library.writer != nil {
                        Button("New Skill", systemImage: "plus") { sheet = .skill(.new) }.buttonStyle(.secondary)
                    }
                }
            } else if library.writer != nil {
                SortableTable("skills.library", rows: library.skills, sortedBy: TableSort(column: "Skill"),
                              columns: columns(library), menu: { skill in
                    Button("Replace…", systemImage: "square.and.pencil") {
                        sheet = .skill(.existing(skill.name, description: skill.description))
                    }
                    Divider()
                    Button("Delete…", systemImage: "trash", role: .destructive) { removal = deletion(skill, library) }
                })
            } else {
                SortableTable("skills.library", rows: library.skills, sortedBy: TableSort(column: "Skill"),
                              columns: columns(library))
            }
            if library.repo == nil { setup(library) } else { health(library) }
            if library.writer == nil {
                Label(library.checkouts.contains(where: \.owner) ? "Connect a machine you own to change the library."
                                                                 : "Only a machine's owners can change its library.",
                      systemImage: "lock")
                    .font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
    }

    /// Deleting `skill`: where from, and whether the repository keeps it.
    func deletion(_ skill: SkillLibrary.Skill, _ library: SkillLibrary) -> DestructiveAction {
        var consequences = ["Its folder and every file in it are deleted."]
        if let repo = library.repo {
            consequences.append("The deletion is pushed to \(repo), so every machine that pulls it loses the skill.")
        }
        return DestructiveAction(
            verb: "Delete", object: "skill", identity: skill.name, scope: library.scope(of: skill.name),
            consequences: consequences, recovery: library.repo.map { "Restore it from \($0)'s history." },
            irreversible: "Its instructions and files are gone. To use it again, you have to write it again."
        ) {
            do {
                try await fleet.deleteSkill(skill.name)
                return nil
            } catch {
                return describe(error)
            }
        }
    }

    /// The skill and its description, the providers it reaches, then a column per machine.
    private func columns(_ library: SkillLibrary) -> [SortableColumn<SkillLibrary.Skill>] {
        var columns: [SortableColumn<SkillLibrary.Skill>] = [
            SortableColumn("Skill", value: \.name) { SkillLabel(name: $0.name, description: $0.description) },
            SortableColumn("Providers", width: 76, value: { $0.providers.count }) { skill in
                HStack(spacing: Space.p4) {
                    ForEach(skill.providers, id: \.self) { provider in
                        ProviderMark(provider: provider, size: 14).help(ModelCatalog.providerName(provider))
                    }
                    if skill.providers.isEmpty { Text("—").foregroundStyle(Theme.tertiary) }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(skill.providers.isEmpty ? "Reaches no agent"
                                    : skill.providers.map(ModelCatalog.providerName).joined(separator: ", "))
            },
        ]
        let behind = Set(library.behind.map(\.hostId))
        for checkout in library.checkouts {
            columns.append(SortableColumn(checkout.name, width: 84, alignment: .center) { skill in
                MachineCell(skill: skill, checkout: checkout, behind: behind.contains(checkout.hostId)) { enabled in
                    run("Could not turn \(skill.name) \(enabled ? "on" : "off")") {
                        try await fleet.setSkillEnabled(skill.name, enabled, on: checkout.hostId)
                    }
                }
            })
        }
        return columns
    }

    /// The library's sync: its repository and how the machines stand, in one line; a machine
    /// that could not pull says why.
    private func health(_ library: SkillLibrary) -> some View {
        let off = !library.behind.isEmpty || !library.stuck.isEmpty
        return VStack(alignment: .leading, spacing: Space.p8) {
            // The page's Pull does the work; this line only says how the machines stand. Where it
            // does not fit, the repository and the health each take their own lines, wrapped.
            let repo = Text(Self.breakingAtSlashes(library.repo ?? "")).font(Theme.monoSmall)
                .foregroundStyle(Theme.secondary).textSelection(.enabled)
            let health = Text(library.health).foregroundStyle(off ? Theme.text : Theme.secondary)
            let glyph = Image(systemName: "arrow.triangle.branch").foregroundStyle(Theme.tertiary)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.p6) {
                    glyph
                    repo.fixedSize()
                    Text("·").foregroundStyle(Theme.tertiary)
                    health.fixedSize()
                }
                HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                    glyph
                    VStack(alignment: .leading, spacing: Space.p2) {
                        repo.fixedSize(horizontal: false, vertical: true)
                        health.fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .font(Theme.meta)
            ForEach(library.stuck.filter { $0.pullError != nil }) { checkout in
                Callout(.danger, title: "\(checkout.name) could not pull", message: checkout.pullError ?? "")
            }
        }
    }

    /// `repo` breaking only after a "/" or ":", so a narrow page never splits a name in it:
    /// "git@github.com:" / "acme/" / "skills.git".
    static func breakingAtSlashes(_ repo: String) -> String {
        var out = ""
        for character in repo {
            if !out.isEmpty, !out.hasSuffix("\u{200B}") { out += "\u{2060}" }
            out.append(character)
            if character == "/" || character == ":" { out += "\u{200B}" }
        }
        return out
    }

    /// While each machine keeps its own library: one line, and syncing it through a git
    /// repository behind it.
    @ViewBuilder private func setup(_ library: SkillLibrary) -> some View {
        HStack(spacing: Space.p8) {
            Text("Each machine keeps its own copy.").font(Theme.meta).foregroundStyle(Theme.secondary)
            if library.setter != nil && !syncing {
                Button("Sync with Git…") { syncing = true }.buttonStyle(.ghost).controlSize(.small).fixedSize()
            }
        }
        if syncing, let setter = library.setter {
            FormField(label: "Git repository",
                      help: "Every machine clones it with its own git access, then pulls what the others push.") {
                HStack(spacing: Space.p8) {
                    TextInput(placeholder: "git@github.com:you/skills.git", text: $repoURL, mono: true)
                        .accessibilityIdentifier("skills-repo-url")
                    Button("Sync") {
                        let url = repoURL.trimmingCharacters(in: .whitespaces)
                        Task {
                            do { try await fleet.setSkillsRepo(url, on: setter) } catch {
                                fleet.toast = .failure("Could not sync with \(url)", error)
                            }
                        }
                    }
                    .buttonStyle(.secondary)
                    .disabled(repoURL.trimmingCharacters(in: .whitespaces).isEmpty)
                    Button("Cancel") { syncing = false }.buttonStyle(.ghost)
                }
            }
            .frame(maxWidth: 560)
        }
    }

    // MARK: Accounts and projects

    @ViewBuilder private func accountTab(_ lists: [AccountSkillList]) -> some View {
        let rows = lists.flatMap { list in
            list.skills.map { SourcedSkill(id: "\(list.id)/\($0.path ?? $0.name)", skill: $0, place: list.title) }
        }
        if rows.isEmpty {
            EmptyState(symbol: "person.crop.circle", title: "No account skills",
                       message: "Skills in an account's own folder, such as ~/.claude/skills, show here.")
        } else {
            SortableTable("skills.account", rows: rows, sortedBy: TableSort(column: "Skill"), columns: [
                SortableColumn("Skill", value: \.skill.name) { SkillLabel(name: $0.skill.name, description: $0.skill.description) },
                SortableColumn("Account", width: 220, value: \.place) {
                    Text($0.place).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                },
            ])
        }
    }

    /// The project skills of one project: the open session's, or one picked.
    @ViewBuilder private func projectTab(_ projects: [ProjectSkills]) -> some View {
        let open = session.flatMap { key in
            fleet.liveMachines.first { $0.hostId == key.hostId }?.sessions.first { $0.sessionId == key.sessionId }?.projectId
        }
        if let shown = projects.first(where: { $0.projectId == projectId }) ?? projects.first(where: { $0.projectId == open })
            ?? projects.first {
            if projects.count > 1 {
                ValueMenu(title: "Project", selection: Binding(get: { shown.projectId }, set: { projectId = $0 }),
                          label: shown.name) {
                    ForEach(projects) { Text($0.name).tag($0.projectId) }
                }
            }
            let rows = shown.skills.map { SourcedSkill(id: $0.path ?? $0.name, skill: $0, place: $0.path ?? $0.name) }
            SortableTable("skills.project", rows: rows, sortedBy: TableSort(column: "Skill"), columns: [
                SortableColumn("Skill", value: \.skill.name) { SkillLabel(name: $0.skill.name, description: $0.skill.description) },
                SortableColumn("Folder", width: 220, truncation: .middle, value: \.place) {
                    Text($0.place).font(Theme.monoSmall).foregroundStyle(Theme.secondary).lineLimit(1).truncationMode(.middle)
                },
            ])
        } else {
            EmptyState(symbol: "folder", title: "No project skills",
                       message: "Skills a project checks in show here once one of its sessions runs.")
        }
    }

    /// Runs a change of the library; a refusal shows as a toast headed `failure`.
    private func run(_ failure: String, _ action: @escaping () async throws -> Void) {
        Task {
            do { try await action() } catch { fleet.toast = .failure(failure, error) }
        }
    }
}

/// The Skills page's actions: **Pull** once there is a repository, **Import** and **New Skill**
/// for an owner.
struct SkillActions: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?

    var body: some View {
        let library = SkillLibrary(fleet.machines)
        if library.repo != nil {
            button("Pull", symbol: "arrow.down.circle") { Task { await Self.pull(fleet) } }
                .disabled(library.pullable.isEmpty)
        }
        if library.writer != nil {
            button("Import", symbol: "square.and.arrow.down") { sheet = .importSkill }
            button("New Skill", symbol: "plus", prominent: true) { sheet = .skill(.new) }
        }
    }

    @ViewBuilder private func button(_ title: String, symbol: String, prominent: Bool = false,
                                     action: @escaping () -> Void) -> some View {
        #if os(iOS)
        Button(title, systemImage: symbol, action: action)
        #else
        PaneButton(title: title, symbol: symbol, prominent: prominent, action: action)
        #endif
    }

    /// Pulls the library on every machine that can; what failed shows as a toast.
    static func pull(_ fleet: Fleet) async {
        let failures = await fleet.pullSkills()
        if !failures.isEmpty {
            fleet.toast = Toast(text: "Could not pull the skills", detail: failures.joined(separator: "\n"), failed: true)
        }
    }
}

/// A skill's name, with its description under it.
private struct SkillLabel: View {
    let name: String
    let description: String

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p2) {
            // A long name wraps, breaking at its hyphens, rather than being cut.
            Text(name).font(Theme.label).foregroundStyle(Theme.text).lineLimit(3)
                .fixedSize(horizontal: false, vertical: true)
            if !description.isEmpty {
                Text(description).font(Theme.meta).foregroundStyle(Theme.secondary).lineLimit(1)
                    .help(description)
            }
        }
    }
}

/// A skill's cell in a machine's column: its switch there, or "On" / "Off" with the reason when
/// the user can't change it there; "Behind" when the machine has not pulled it yet; a dash when
/// the machine does not have it.
private struct MachineCell: View {
    let skill: SkillLibrary.Skill
    let checkout: SkillLibrary.Checkout
    let behind: Bool
    let setEnabled: (Bool) -> Void

    var body: some View {
        if let presence = skill.machines.first(where: { $0.hostId == checkout.hostId }),
           let reason = checkout.readOnlyReason {
            // Not a dimmed switch: the state as a word, and why it can't change.
            Text(presence.enabled ? "On" : "Off").font(Theme.body).foregroundStyle(Theme.secondary)
                .help(reason)
                .accessibilityLabel("\(skill.name) \(presence.enabled ? "on" : "off") on \(checkout.name). \(reason).")
                .accessibilityIdentifier("skill-\(skill.name)-\(checkout.hostId)")
        } else if let presence = skill.machines.first(where: { $0.hostId == checkout.hostId }) {
            Toggle(isOn: Binding(get: { presence.enabled }, set: setEnabled)) {
                Text("\(skill.name) on \(checkout.name)")
            }
            // The settings switch, accent when on, so on and off read apart in dark too.
            .toggleStyle(.settings)
            .labelsHidden()
            .controlSize(.small)
            .accessibilityIdentifier("skill-\(skill.name)-\(checkout.hostId)")
        } else if behind {
            Badge("Behind", tone: .warning)
                .help("\(checkout.name) has not pulled \(skill.name) yet")
        } else {
            Text("—").foregroundStyle(Theme.tertiary)
                .help("Not on \(checkout.name)")
                .accessibilityLabel("Not on \(checkout.name)")
        }
    }
}

/// An account or project skill, with where it is.
private struct SourcedSkill: Identifiable {
    let id: String
    let skill: SessionSkill
    /// The account and machine, or the folder in the repository.
    let place: String
}

/// What the skill editor writes: a new skill, or one of the library's.
enum SkillEditing: Identifiable, Hashable {
    case new
    case existing(String, description: String)

    var id: Self { self }
}

/// Writes a skill's `SKILL.md`: its name, description and instructions. herder cannot read a
/// skill's files back, so writing over one in the library asks first, saying it replaces the
/// whole skill wherever it reaches.
// screen: skill-editor
struct SkillEditorSheet: View {
    let fleet: Fleet
    let editing: SkillEditing
    @State private var document = SkillDocument()
    @State private var error: String?
    @State private var replacing: DestructiveAction?
    @Environment(\.dismiss) private var dismiss

    private var isNew: Bool { editing == .new }

    var body: some View {
        let library = SkillLibrary(fleet.machines)
        let exists = library.skills.contains { $0.name == document.name }
        SheetScaffold(title: isNew ? "New Skill" : "Replace \(document.name)",
                      subtitle: "Saved to the library on your machines") {
            if exists {
                Callout(.warning, title: "Saving replaces \(document.name) on \(library.scope(of: document.name).place)",
                        message: "herder can't read a skill's files back, so its current instructions aren't shown. Saving writes a new SKILL.md with only what is here and deletes the skill's other files.")
            }
            FormField(label: "Name", help: isNew ? "Lowercase letters, digits and hyphens." : "") {
                TextInput(placeholder: "review-pr", text: $document.name, mono: true)
                    .disabled(!isNew)
                    .accessibilityIdentifier("skill-name")
            }
            FormField(label: "Description", help: "When an agent should use it.") {
                TextInput(placeholder: "Review a pull request before it merges", text: $document.description, lines: 1...3)
                    .accessibilityIdentifier("skill-description")
            }
            FormField(label: "Instructions", help: "Markdown.") {
                TextInput(placeholder: "Steps the agent follows…", text: $document.body, mono: true, lines: 8...20)
                    .accessibilityIdentifier("skill-body")
            }
            if let error {
                Callout(.danger, title: "Could not save \(document.name)", message: error)
            }
        } footer: {
            Spacer()
            ActionButton(title: exists ? "Replace…" : "Save", style: .primary) {
                if exists { replacing = replacement(library) } else { await save() }
            }
            .frame(maxWidth: 200)
            .disabled(!SkillDocument.isValidName(document.name)
                      || document.description.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        .destructiveConfirmation($replacing)
        .onAppear {
            if case .existing(let name, let description) = editing {
                document = SkillDocument(name: name, description: description)
            }
        }
    }

    /// Writing over the library's skill of this name.
    func replacement(_ library: SkillLibrary) -> DestructiveAction {
        let name = document.name
        return DestructiveAction(
            verb: "Replace", object: "skill", identity: name, scope: library.scope(of: name), preposition: "on",
            consequences: ["Its instructions become the ones written here.", "Its other files are deleted."],
            recovery: library.repo.map { "Restore the old version from \($0)'s history." },
            irreversible: "Its current instructions and files are gone. To use them again, you have to write them again."
        ) {
            do {
                try await fleet.putSkill(name, files: document.files)
                dismiss()
                return nil
            } catch {
                return describe(error)
            }
        }
    }

    private func save() async {
        do {
            try await fleet.putSkill(document.name, files: document.files)
            dismiss()
        } catch {
            self.error = describe(error)
        }
    }
}

/// Imports a skill: a folder picked on this device, or one in a git repository. A folder named
/// as a skill of the library asks first, as it replaces that skill.
// screen: skill-import
struct SkillImportSheet: View {
    enum Source: Hashable { case folder, git }

    let fleet: Fleet
    @State private var source = Source.folder
    @State private var choosing = false
    @State private var folder: URL?
    @State private var files: [SkillFile] = []
    @State private var name = ""
    @State private var url = ""
    @State private var path = ""
    @State private var error: String?
    @State private var replacing: DestructiveAction?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let library = SkillLibrary(fleet.machines)
        let exists = source == .folder && library.skills.contains { $0.name == name }
        SheetScaffold(title: "Import Skill", subtitle: "Copied into the library on your machines", height: 480) {
            ChoiceChips(options: [(Source.folder, "Folder", "On this device"), (.git, "Git", "From a repository")],
                        selection: $source)
            switch source {
            case .folder:
                FormField(label: "Folder", help: "A folder with a SKILL.md at its top; all of it is copied.") {
                    Button { choosing = true } label: {
                        Label(folder.map { "\($0.lastPathComponent) · \(files.count) file\(files.count == 1 ? "" : "s")" }
                              ?? "Choose Folder…", systemImage: "folder")
                    }
                    .buttonStyle(.secondary)
                    .fixedSize()
                    .accessibilityIdentifier("skill-import-folder")
                }
                if folder != nil {
                    FormField(label: "Name") {
                        TextInput(placeholder: "review-pr", text: $name, mono: true)
                            .accessibilityIdentifier("skill-import-name")
                    }
                }
                if exists {
                    Callout(.warning, title: "The library has a skill named \(name)",
                            message: "Importing replaces it on \(library.scope(of: name).place), with all of its files.")
                }
            case .git:
                FormField(label: "Repository", help: "The machine clones it with its own git access.") {
                    TextInput(placeholder: "https://github.com/you/skills.git", text: $url, mono: true)
                        .accessibilityIdentifier("skill-import-url")
                }
                FormField(label: "Folder", help: "A skill of the same name already in the library is replaced.",
                          optional: true) {
                    TextInput(placeholder: "skills/review-pr", text: $path, mono: true)
                        .accessibilityIdentifier("skill-import-path")
                }
            }
            if let error {
                Callout(.danger, title: "Could not import", message: error)
            }
        } footer: {
            Spacer()
            ActionButton(title: exists ? "Replace…" : "Import", style: .primary) {
                if exists { replacing = replacement(library) } else { await importSkill() }
            }
            .frame(maxWidth: 200)
            .disabled(!ready)
        }
        .destructiveConfirmation($replacing)
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
            pick(result)
        }
    }

    private var ready: Bool {
        switch source {
        case .folder: !files.isEmpty && SkillDocument.isValidName(name)
        case .git: !url.trimmingCharacters(in: .whitespaces).isEmpty
        }
    }

    /// Importing the folder over the library's skill of its name.
    func replacement(_ library: SkillLibrary) -> DestructiveAction {
        let name = self.name
        return DestructiveAction(
            verb: "Replace", object: "skill", identity: name, scope: library.scope(of: name), preposition: "on",
            consequences: ["Its files become the \(files.count) in \(folder?.lastPathComponent ?? "the folder"); the others are deleted."],
            recovery: library.repo.map { "Restore the old version from \($0)'s history." },
            irreversible: "Its current instructions and files are gone. To use them again, you have to write them again."
        ) {
            do {
                try await fleet.putSkill(name, files: files)
                dismiss()
                return nil
            } catch {
                return describe(error)
            }
        }
    }

    private func pick(_ result: Result<URL, Error>) {
        do {
            let picked = try result.get()
            files = try SkillFolder.files(at: picked)
            folder = picked
            name = SkillFolder.name(of: picked.lastPathComponent)
            error = nil
        } catch {
            folder = nil
            files = []
            self.error = describe(error)
        }
    }

    private func importSkill() async {
        do {
            switch source {
            case .folder:
                try await fleet.putSkill(name, files: files)
            case .git:
                try await fleet.importSkill(gitURL: url.trimmingCharacters(in: .whitespaces),
                                            path: path.trimmingCharacters(in: .whitespaces))
            }
            dismiss()
        } catch {
            self.error = describe(error)
        }
    }
}
