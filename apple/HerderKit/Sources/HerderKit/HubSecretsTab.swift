import Herder
import SwiftUI

/// A hub's Secrets tab, for its owners: each set with its secrets and the machines that get it,
/// then the latest fetches. Owners create and delete sets, add, replace and delete secrets, and
/// switch a set on or off for each of the hub's machines. A value is typed into a secure field
/// and never shown again.
// screen: hub-secrets
struct HubSecretsTab: View {
    let secrets: HubSecrets
    /// The hub, as the fleet lists it: its name and its machines.
    let hub: Machine?
    @State private var creatingSet = false
    @State private var editor: SecretEditor?
    @State private var removal: DestructiveAction?
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p24) {
            switch secrets.list {
            case .asking:
                ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.p40)
            case .failed(let why):
                Callout(tone: .danger, title: "Couldn’t list the secrets", message: why) {
                    Button("Try again") { Task { await secrets.reload() } }.buttonStyle(.secondary)
                }
                .accessibilityIdentifier("secrets-error")
            case .loaded where secrets.sets.isEmpty:
                EmptyState(symbol: "key", title: "No secrets yet",
                           message: "Secrets live in sets. Create a set, add secrets to it, then choose which machines get it.") {
                    newSetButton.buttonStyle(.primary)
                }
            case .loaded:
                if let error {
                    Callout(.danger, title: "That didn’t go through", message: error)
                        .accessibilityIdentifier("secrets-error")
                }
                SectionHeader(title: "Sets", count: secrets.sets.count) { newSetButton.buttonStyle(.secondary) }
                ForEach(secrets.sets, id: \.name) { set in
                    SetSection(set: set, secrets: secrets, hosts: hosts(of: set),
                               add: { editor = SecretEditor(secrets: secrets, set: set.name) },
                               replace: { editor = SecretEditor(secrets: secrets, replacing: $0) },
                               delete: { removal = deletion(of: $0) },
                               deleteSet: { removal = deletion(of: set) },
                               failed: { error = $0 })
                }
                audit
            }
        }
        .sheet(isPresented: $creatingSet) { NewSetSheet(secrets: secrets, hub: hubName) }
        .sheet(item: Binding(get: { editor.map(EditorItem.init) }, set: { if $0 == nil { editor = nil } })) { item in
            SecretEditorSheet(editor: item.editor, hub: hubName)
        }
        .destructiveConfirmation($removal)
    }

    private var hubName: String { hub?.name ?? "" }

    /// The one way to add a set: the primary action of an empty tab, a quiet one in the Sets
    /// header once there are some.
    private var newSetButton: some View {
        Button("New set…") { creatingSet = true }
            .controlSize(.small)
            .accessibilityIdentifier("secret-set-new")
    }

    private func hosts(of set: SecretSet) -> [(id: HostId, name: String?)] {
        HubSecrets.hosts(of: set, hubHosts: hub?.hosts ?? [])
    }

    /// The machines `set` is granted to, by name: "work-mbp and trash-can-01".
    private func grantees(of set: String) -> String? {
        guard let set = secrets.sets.first(where: { $0.name == set }), !set.hosts.isEmpty else { return nil }
        let names = hosts(of: set).filter { set.hosts.contains($0.id) }.map { $0.name ?? $0.id }
        return ListFormatter.localizedString(byJoining: names)
    }

    func deletion(of secret: SecretInfo) -> DestructiveAction {
        var lost: [String] = []
        if let machines = grantees(of: secret.set) {
            lost.append("Sessions on \(machines) no longer get \(secret.name).")
        }
        return DestructiveAction(verb: "Delete", object: "secret", identity: secret.name,
                                 detail: "In the set \(secret.set)", scope: .hub(hubName),
                                 consequences: lost, recovery: nil,
                                 irreversible: "Its value is deleted, and herder never keeps a copy. To use \(secret.name) again, add it and paste the value again.") {
            await refusal { try await secrets.deleteSecret(secret) }
        }
    }

    func deletion(of set: SecretSet) -> DestructiveAction {
        // The hub deletes only an empty set, so only its grants go with it.
        let lost = grantees(of: set.name).map { ["Sessions on \($0) no longer get it."] } ?? []
        return DestructiveAction(verb: "Delete", object: "set", identity: set.name, scope: .hub(hubName),
                                 consequences: lost, recovery: "Create it again and choose its machines again.") {
            await refusal { try await secrets.deleteSet(set.name) }
        }
    }

    /// Runs `action`: nil once done, else why it was refused.
    private func refusal(_ action: () async throws -> Void) async -> String? {
        do {
            try await action()
            return nil
        } catch {
            return describe(error)
        }
    }

    /// The latest fetches: which secret, by which machine's session, when.
    private var audit: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Recent access", count: fetches.isEmpty ? nil : fetches.count)
            SettingsGroup {
                switch secrets.audit {
                case .asking:
                    ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: Theme.rowHeight)
                case .failed(let why):
                    EmptyRow(text: why)
                case .loaded(let entries) where entries.isEmpty:
                    EmptyRow(text: "No session has fetched a secret yet")
                case .loaded(let entries):
                    ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
                        if index > 0 { RowDivider() }
                        // The set leads the subtitle, not the trailing edge: a long one there
                        // squeezes who fetched it to a few letters on an iPhone.
                        DataRow(title: entry.name, subtitle: "\(entry.set) · \(Self.fetcher(entry, hosts: hub?.hosts ?? []))",
                                titleTruncation: .middle) {
                            Text(Self.ago(entry.at)).font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                        }
                    }
                }
            }
        }
    }

    private var fetches: [SecretAccess] {
        guard case .loaded(let entries) = secrets.audit else { return [] }
        return entries
    }

    /// Who fetched it: "work-mbp · session 01JD8ZK3", or "work-mbp · for mcp:stripe" when the
    /// machine fetched it for its own use.
    nonisolated static func fetcher(_ entry: SecretAccess, hosts: [FleetHost]) -> String {
        let host = hosts.first { $0.hostId == entry.hostId }?.hostName ?? entry.hostId
        if let session = entry.sessionId { return "\(host) · session \(session)" }
        if let purpose = entry.purpose { return "\(host) · for \(purpose)" }
        return host
    }

    /// "3m ago", or "now".
    static func ago(_ at: String) -> String {
        let age = Timestamp.age(Timestamp.date(at), now: .now)
        return age == "now" || age.isEmpty ? age : "\(age) ago"
    }
}

/// The editor as a sheet item: one per editor opened.
private struct EditorItem: Identifiable {
    let editor: SecretEditor
    var id: ObjectIdentifier { ObjectIdentifier(editor) }
}

/// A set: its name with its actions, its secrets with a row that adds one, then the hub's
/// machines, each a switch that grants it the set.
private struct SetSection: View {
    let set: SecretSet
    let secrets: HubSecrets
    let hosts: [(id: HostId, name: String?)]
    let add: () -> Void
    let replace: (SecretInfo) -> Void
    let delete: (SecretInfo) -> Void
    let deleteSet: () -> Void
    let failed: (String) -> Void
    /// Grants being changed, until the hub lists the set again.
    @State private var asked: [HostId: Bool] = [:]

    var body: some View {
        let inSet = secrets.secrets(in: set.name)
        VStack(alignment: .leading, spacing: Space.p8) {
            // As a SectionHeader, but a set's name wraps rather than cuts: it is a name people
            // tell sets apart by.
            HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                NameText(text: set.name, font: Theme.title)
                Text("\(inSet.count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                Spacer(minLength: Space.p8)
                MoreMenu(help: "Actions for the set \(set.name)") {
                    Button("Add secret…", systemImage: "plus", action: add)
                    Divider()
                    // The hub deletes only an empty set: its secrets go one by one first.
                    Button("Delete set…", systemImage: "trash", role: .destructive, action: deleteSet)
                        .disabled(!inSet.isEmpty)
                }
                .controlSize(.small)
                .accessibilityIdentifier("secret-set-menu-\(set.name)")
            }
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isHeader)
            SettingsGroup {
                ForEach(inSet, id: \.name) { secret in
                    SecretRow(secret: secret, replace: { replace(secret) }, delete: { delete(secret) })
                    RowDivider()
                }
                AddRow(title: "Add secret…", action: add)
                    .accessibilityIdentifier("secret-add-\(set.name)")
            }
            Text("Machines that get \(set.name)").font(Theme.label).foregroundStyle(Theme.secondary)
                .padding(.top, Space.p8)
            SettingsGroup {
                if hosts.isEmpty {
                    EmptyRow(text: "No machine is linked to this hub yet")
                }
                ForEach(Array(hosts.enumerated()), id: \.element.id) { index, host in
                    if index > 0 { RowDivider() }
                    let granted = set.hosts.contains(host.id)
                    SwitchRow(title: host.name ?? host.id,
                              isOn: Binding(get: { asked[host.id] ?? granted }, set: { grant($0, host.id) }))
                        .disabled(asked[host.id] != nil)
                        .accessibilityIdentifier("secret-grant-\(set.name)-\(host.id)")
                }
            }
        }
        .onChange(of: set.hosts) { asked = [:] }
    }

    private func grant(_ on: Bool, _ host: HostId) {
        asked[host] = on
        Task {
            do {
                try await secrets.setGranted(on, set: set.name, host: host)
            } catch {
                failed(describe(error))
            }
            asked[host] = nil
        }
    }
}

/// A secret: its name, what it is for, and when it was last saved; never its value. Its
/// actions are in its menu.
private struct SecretRow: View {
    let secret: SecretInfo
    let replace: () -> Void
    let delete: () -> Void

    var body: some View {
        DataRow(title: secret.name, subtitle: secret.description, titleTruncation: .middle) {
            Text(HubSecretsTab.ago(secret.updatedAt)).font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                .help("Value last saved")
        } menu: {
            Button("Replace value…", systemImage: "arrow.triangle.2.circlepath", action: replace)
                .accessibilityIdentifier("secret-replace-\(secret.set)-\(secret.name)")
            Divider()
            Button("Delete secret…", systemImage: "trash", role: .destructive, action: delete)
                .accessibilityIdentifier("secret-delete-\(secret.set)-\(secret.name)")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("secret-\(secret.set)-\(secret.name)")
    }
}

/// Creates a set: its name, then Create.
struct NewSetSheet: View {
    let secrets: HubSecrets
    let hub: String
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var error = ""
    @State private var sending = false

    var body: some View {
        SheetScaffold(title: "New set", subtitle: hub.isEmpty ? "" : "On \(hub)", height: 260) {
            FormField(label: "Name", help: "Lowercase letters, digits and hyphens, such as prod or coingate-prod.",
                      error: error) {
                TextInput(placeholder: "prod", text: $name, mono: true)
                    .onSubmit(create)
                    .accessibilityIdentifier("secret-set-name")
            }
        } footer: {
            Spacer()
            Button("Create set", action: create)
                .buttonStyle(.primary)
                .keyboardShortcut(.defaultAction)
                .disabled(sending || name.trimmingCharacters(in: .whitespaces).isEmpty)
                .accessibilityIdentifier("secret-set-create")
        }
    }

    private func create() {
        guard !sending else { return }
        sending = true
        error = ""
        Task {
            do {
                try await secrets.createSet(name)
                dismiss()
            } catch {
                self.error = describe(error)
            }
            sending = false
        }
    }
}

/// Adds a secret to a set or replaces one's value: its name, description and value, typed into
/// a secure field or read from a file, which keeps a multi-line value such as a PEM key whole.
/// The value is gone once saved, or refused.
struct SecretEditorSheet: View {
    @Bindable var editor: SecretEditor
    let hub: String
    @Environment(\.dismiss) private var dismiss
    @State private var choosingFile = false

    var body: some View {
        SheetScaffold(title: editor.replacing ? "Replace value" : "Add secret", subtitle: subtitle, height: 400) {
            if !editor.replacing {
                FormField(label: "Name", help: "As an environment variable: A–Z, 0–9 and _, such as API_KEY.",
                          error: message(for: .name)) {
                    TextInput(placeholder: "API_KEY", text: $editor.name, mono: true)
                        .accessibilityIdentifier("secret-name")
                }
            }
            FormField(label: "Description", help: "Agents read it to pick the right secret.",
                      error: message(for: .description)) {
                TextInput(placeholder: "What it is for, such as deploys to staging", text: $editor.description)
                    .accessibilityIdentifier("secret-description")
            }
            FormField(label: "Value", help: "Hidden once saved. To change it later, replace it.",
                      error: message(for: .value)) {
                HStack(spacing: Space.p8) {
                    if let file = editor.file {
                        fromFile(file)
                    } else {
                        TextInput(placeholder: "Value", text: $editor.value.text, mono: true, secure: true)
                            .accessibilityIdentifier("secret-value")
                    }
                    Button("From file…") { choosingFile = true }
                        .buttonStyle(.secondary)
                        .accessibilityIdentifier("secret-from-file")
                }
            }
            if let error = editor.error, editor.errorPart == nil {
                Callout(.danger, title: "Couldn’t save it", message: error)
                    .accessibilityIdentifier("secret-error")
            }
        } footer: {
            Spacer()
            Button {
                Task { if await editor.save() { dismiss() } }
            } label: {
                if editor.sending { ProgressView().controlSize(.small).tint(Theme.onAccent) } else {
                    Text(editor.replacing ? "Replace value" : "Add secret")
                }
            }
            .buttonStyle(.primary)
            .keyboardShortcut(.defaultAction)
            .disabled(editor.sending)
            .accessibilityIdentifier("secret-save")
        }
        .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { editor.read(url) }
        }
    }

    /// "STRIPE_API_KEY in prod on home-hub", "In prod on home-hub".
    private var subtitle: String {
        let place = hub.isEmpty ? editor.set : "\(editor.set) on \(hub)"
        return editor.replacing ? "\(editor.name) in \(place)" : "In \(place)"
    }

    private func message(for part: SecretEditor.Part) -> String {
        editor.errorPart == part ? editor.error ?? "" : ""
    }

    /// The file the value was read from, never the value, with a way to drop it.
    private func fromFile(_ file: String) -> some View {
        HStack(spacing: Space.p8) {
            Image(systemName: "doc.text").foregroundStyle(Theme.secondary)
            Text("\(file) · \(SecretStoreAsk.size(UInt64(editor.value.text.utf8.count)))")
                .font(Theme.body).foregroundStyle(Theme.text).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
            IconButton(symbol: "xmark", help: "Type a Value Instead") { editor.clearFile() }
                .controlSize(.small)
        }
        .padding(.leading, Space.p12)
        .padding(.trailing, Space.p4)
        .frame(maxWidth: .infinity, minHeight: ControlHeight.md)
        .surface(radius: Radius.md, border: Theme.strokeStrong)
        .accessibilityIdentifier("secret-file")
    }
}
