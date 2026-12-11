import Herder
import SwiftUI

/// A hub's web artifacts, for its owners: the settings of its `[hub.web]` table, what the last
/// check found, and the artifacts it publishes. A change goes to the hub, which applies it at
/// once or refuses it and keeps what it had. The keys of a bucket stay in the hub's
/// environment: no command carries them, so this never asks for them.
@MainActor @Observable
final class HubWebArtifacts {
    typealias Send = @MainActor (CommandBody) async throws -> CommandResult

    let hub: HostId
    private let send: Send
    private(set) var web: Load<WebArtifacts> = .asking
    /// Newest first.
    private(set) var published: Load<[PublishedArtifact]> = .asking
    /// The last check, nil until one is asked for.
    private(set) var check: Load<WebArtifactsCheck>?

    init(hub: HostId, send: @escaping Send) {
        self.hub = hub
        self.send = send
    }

    /// The web artifacts of `hub`, sent through `fleet`.
    convenience init(fleet: Fleet, hub: HostId) {
        let client = fleet.client
        self.init(hub: hub) { try await client.send(hostId: hub, command: $0) }
    }

    /// Asks the hub for its settings and what it publishes.
    func reload() async {
        do {
            web = .loaded(try await answer(.getWebArtifacts))
        } catch {
            web = .failed(describe(error))
        }
        await list()
    }

    /// Has the hub apply `settings`; on a refusal, it keeps what it had, and so does this.
    func apply(_ settings: WebArtifactSettings) async throws {
        web = .loaded(try await answer(.setWebArtifacts(settings: settings)))
        await list()
    }

    /// Has the hub check `settings`: HTTPS through the public URL, and storage with a
    /// throwaway object.
    func runCheck(_ settings: WebArtifactSettings) async {
        check = .asking
        do {
            guard case .webArtifactsCheck(let found) = try await send(.checkWebArtifacts(settings: settings)) else {
                throw HerderError.Local(detail: "the hub did not check its web artifacts")
            }
            check = .loaded(found)
        } catch {
            check = .failed(describe(error))
        }
    }

    /// Stops both of `artifact`'s links and deletes its published versions.
    func unpublish(_ artifact: PublishedArtifact) async throws {
        _ = try await send(.unpublishArtifact(artifactId: artifact.artifactId))
        await list()
    }

    private func list() async {
        do {
            guard case .publishedArtifacts(let artifacts) = try await send(.listPublishedArtifacts) else {
                throw HerderError.Local(detail: "the hub did not list what it publishes")
            }
            published = .loaded(artifacts)
        } catch {
            published = .failed(describe(error))
        }
    }

    private func answer(_ command: CommandBody) async throws -> WebArtifacts {
        guard case .webArtifacts(let web) = try await send(command) else {
            throw HerderError.Local(detail: "the hub did not answer with its web artifacts")
        }
        return web
    }
}

/// The settings as the form edits them: text as typed, a bucket's fields kept while Disk is
/// picked, so switching back loses nothing.
struct WebArtifactsDraft: Equatable {
    var enabled = false
    var listen = ""
    var publicUrl = ""
    var retentionDays = ""
    var bucket = false
    var bucketName = ""
    var endpoint = ""
    var region = ""
    var pathStyle = true

    init() {}

    init(_ settings: WebArtifactSettings) {
        enabled = settings.enabled
        listen = settings.listen ?? ""
        publicUrl = settings.publicUrl ?? ""
        retentionDays = settings.retentionDays.map { String($0) } ?? ""
        if case .s3(let name, let endpoint, let region, let pathStyle) = settings.storage {
            bucket = true
            bucketName = name
            self.endpoint = endpoint ?? ""
            self.region = region ?? ""
            self.pathStyle = pathStyle
        }
    }

    /// What `retentionDays` says is wrong, if anything; the hub checks the rest.
    var retentionProblem: String? {
        let days = retentionDays.trimmingCharacters(in: .whitespaces)
        guard !days.isEmpty else { return nil }
        guard let value = UInt32(days), value > 0 else { return "A whole number of days, at least 1." }
        return nil
    }

    /// The settings to send, blank fields left out.
    func settings() throws -> WebArtifactSettings {
        if let problem = retentionProblem { throw HerderError.Local(detail: problem) }
        func value(_ text: String) -> String? {
            let text = text.trimmingCharacters(in: .whitespaces)
            return text.isEmpty ? nil : text
        }
        let storage: WebArtifactStorage = bucket
            ? .s3(bucket: bucketName.trimmingCharacters(in: .whitespaces), endpoint: value(endpoint),
                  region: value(region), pathStyle: pathStyle)
            : .disk
        return WebArtifactSettings(enabled: enabled, listen: value(listen), publicUrl: value(publicUrl),
                                   retentionDays: value(retentionDays).flatMap { UInt32($0) }, storage: storage)
    }
}

extension HubWebArtifacts {
    /// What Integrations says of these web artifacts: "On · https://artifacts.example.com",
    /// "Off", or why they couldn't be read.
    var status: String {
        switch web {
        case .asking: ""
        case .failed(let why): why
        case .loaded(let web):
            web.settings.enabled ? ["On", web.settings.publicUrl].compactMap(\.self).joined(separator: " · ") : "Off"
        }
    }

    /// Whether they are on: set up, so Integrations lists them as installed.
    var isOn: Bool {
        if case .loaded(let web) = web { web.settings.enabled } else { false }
    }

    /// Whether the hub's herder is too old to serve them: Integrations lists no row for it.
    var tooOld: Bool {
        if case .failed(let why) = web { why == HerderError.newerHerder } else { false }
    }
}

/// Web artifacts on a hub, opened from Integrations, for its owners: the hub's web artifact
/// settings, its check and what it publishes (`WebArtifactsForm`).
// screen: web-artifacts
struct WebArtifactsPage: View {
    let fleet: Fleet
    let hub: HostId
    @State private var artifacts: HubWebArtifacts

    init(fleet: Fleet, hub: HostId, artifacts: HubWebArtifacts? = nil) {
        self.fleet = fleet
        self.hub = hub
        _artifacts = State(initialValue: artifacts ?? HubWebArtifacts(fleet: fleet, hub: hub))
    }

    var body: some View {
        let machine = fleet.liveMachines.first { $0.hostId == hub }
        let title = Page.webArtifacts(hub).title(in: fleet)
        DetailPage(title: title, status: artifacts.status) {
            IconButton(symbol: "arrow.clockwise", help: "Reload") { Task { await artifacts.reload() } }
        } content: {
            if machine?.role == .owner {
                WebArtifactsForm(artifacts: artifacts, hub: machine?.name ?? "")
            } else {
                EmptyState(symbol: "link", title: "Only the hub’s owners set up web artifacts",
                           message: "Ask an owner of this hub to change them.")
                    .surface()
            }
        }
        .task { await artifacts.reload() }
        .navigationTitle(title)
    }
}

/// A hub's web artifacts, for its owners: whether it serves artifact links and where, where it
/// keeps their files, a check of both, and what it publishes, each with an Unpublish. When the
/// hub's config file has a `[hub.web]` table the settings are read-only here, and still checked.
struct WebArtifactsForm: View {
    let artifacts: HubWebArtifacts
    /// The hub's name.
    let hub: String
    @State private var draft = WebArtifactsDraft()
    /// The settings the draft started from, to tell whether it changed.
    @State private var original: WebArtifactsDraft?
    @State private var error: String?
    @State private var applying = false
    @State private var removal: DestructiveAction?
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p24) {
            switch artifacts.web {
            case .asking:
                ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.p40)
            case .failed(let why):
                Callout(tone: .danger, title: "Couldn’t read the hub’s web artifacts", message: why) {
                    Button("Try again") { Task { await artifacts.reload() } }.buttonStyle(.secondary)
                }
                .accessibilityIdentifier("web-artifacts-error")
            case .loaded(let web):
                settings(web)
                checkSection
                publishedSection
            }
        }
        .onChange(of: loadedDraft, initial: true) { _, loaded in
            // The form follows what the hub has, unless the owner is editing it.
            guard let loaded, original == nil || draft == original else { return }
            draft = loaded
            original = loaded
        }
        .destructiveConfirmation($removal)
    }

    private var loadedDraft: WebArtifactsDraft? {
        if case .loaded(let web) = artifacts.web { WebArtifactsDraft(web.settings) } else { nil }
    }

    @ViewBuilder private func settings(_ web: WebArtifacts) -> some View {
        if web.deployment {
            Callout(.info, title: "Managed by the hub’s config file",
                    message: "To set these here instead, remove the [hub.web] section from the hub’s config, restart the hub, then set them again here. Until then they’re read-only.")
                .accessibilityIdentifier("web-artifacts-deployment")
        }
        VStack(alignment: .leading, spacing: Space.p16) {
            SettingsList(title: "Links") {
                SwitchRow(title: "Artifact links",
                          detail: "Published files get links anyone can open. While off, they stay in their herder threads.",
                          isOn: $draft.enabled)
                    .accessibilityIdentifier("web-artifacts-enabled")
            }
            FormField(label: "Listener", help: "Where the hub’s web listener binds, as ip:port, for your HTTPS proxy or tunnel to reach.") {
                TextInput(placeholder: "127.0.0.1:8080", text: $draft.listen, mono: true)
            }
            FormField(label: "Public URL", help: "The HTTPS address links start with.") {
                TextInput(placeholder: "https://artifacts.example.com", text: $draft.publicUrl, mono: true)
            }
            FormField(label: "Keep versions for", help: "Days. An artifact’s latest version is always kept; blank keeps every version.",
                      error: draft.retentionProblem ?? "", optional: true) {
                TextInput(placeholder: "365", text: $draft.retentionDays, mono: true)
            }
        }
        .disabled(web.deployment)
        VStack(alignment: .leading, spacing: Space.p16) {
            SectionHeader("Storage")
            Picker("Storage", selection: $draft.bucket) {
                Text("Hub’s disk").tag(false)
                Text("Bucket").tag(true)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            .accessibilityIdentifier("web-artifacts-storage")
            if draft.bucket {
                FormField(label: "Bucket") {
                    TextInput(placeholder: "herder-artifacts", text: $draft.bucketName, mono: true)
                }
                FormField(label: "Endpoint", help: "The service’s URL, when it is not AWS: R2’s account endpoint, say.", optional: true) {
                    TextInput(placeholder: "https://<account>.r2.cloudflarestorage.com", text: $draft.endpoint, mono: true)
                }
                FormField(label: "Region", help: "auto for R2.", optional: true) {
                    TextInput(placeholder: "auto", text: $draft.region, mono: true)
                }
                SettingsGroup {
                    SwitchRow(title: "Bucket in the path", detail: "Address the bucket in the URL’s path, not as a subdomain.",
                              isOn: $draft.pathStyle)
                }
                keys(web.storageKeys)
            } else {
                Text("Files are kept in the hub’s data directory.").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
        .disabled(web.deployment)
        if let error {
            Callout(.danger, title: "The hub kept its settings", message: error)
                .accessibilityIdentifier("web-artifacts-refused")
        }
        HStack(spacing: Space.p8) {
            Button("Check") {
                guard let settings = try? draft.settings() else { return }
                Task { await artifacts.runCheck(settings) }
            }
            .buttonStyle(.secondary)
            .disabled(draft.retentionProblem != nil || artifacts.check.isAsking)
            .accessibilityIdentifier("web-artifacts-check")
            if !web.deployment {
                Button(applying ? "Applying…" : "Apply") { apply() }
                    .buttonStyle(.primary)
                    .disabled(applying || draft == original || draft.retentionProblem != nil)
                    .accessibilityIdentifier("web-artifacts-apply")
            }
        }
        .controlSize(.small)
    }

    /// Whether the hub has a bucket's keys; never what they are.
    private func keys(_ present: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
            Image(systemName: present ? "checkmark.circle.fill" : "exclamationmark.circle.fill")
                .foregroundStyle(present ? Theme.success : Theme.attention)
            Text(present ? "The keys are in the hub’s environment."
                 : "No keys yet: set HERDER_ARTIFACTS_ACCESS_KEY_ID and HERDER_ARTIFACTS_SECRET_ACCESS_KEY in the hub’s environment.")
                .font(Theme.meta).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityIdentifier("web-artifacts-keys")
    }

    @ViewBuilder private var checkSection: some View {
        if let check = artifacts.check {
            VStack(alignment: .leading, spacing: Space.p8) {
                SectionHeader("Check")
                SettingsGroup {
                    switch check {
                    case .asking:
                        ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: Theme.rowHeight)
                    case .failed(let why):
                        EmptyRow(text: why)
                    case .loaded(let found):
                        ProbeRow(title: "HTTPS", probe: found.https)
                        RowDivider()
                        ProbeRow(title: "Storage", probe: found.storage)
                    }
                }
            }
            .accessibilityIdentifier("web-artifacts-check-result")
        }
    }

    private var publishedSection: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            let listed: [PublishedArtifact] = if case .loaded(let list) = artifacts.published { list } else { [] }
            SectionHeader("Published", count: listed.isEmpty ? nil : listed.count)
            SettingsGroup {
                switch artifacts.published {
                case .asking:
                    ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: Theme.rowHeight)
                case .failed(let why):
                    EmptyRow(text: why)
                case .loaded(let list) where list.isEmpty:
                    EmptyRow(text: "Nothing yet: an agent’s publish shares a link here")
                case .loaded(let list):
                    ForEach(Array(list.enumerated()), id: \.element.artifactId) { index, artifact in
                        if index > 0 { RowDivider() }
                        DataRow(title: Self.title(artifact), subtitle: Self.summary(artifact),
                                open: { if let url = URL(string: artifact.url) { openURL(url) } }) {
                            EmptyView()
                        } menu: {
                            Button("Unpublish…", systemImage: "trash", role: .destructive) {
                                removal = unpublishing(artifact)
                            }
                        }
                    }
                }
            }
        }
    }

    static func title(_ artifact: PublishedArtifact) -> String {
        artifact.title ?? "Untitled"
    }

    /// "3 versions · updated 2h ago".
    static func summary(_ artifact: PublishedArtifact) -> String {
        let versions = artifact.versions == 1 ? "1 version" : "\(artifact.versions) versions"
        let ago = HubSecretsTab.ago(artifact.updatedAt)
        return ago.isEmpty ? versions : "\(versions) · updated \(ago)"
    }

    /// What unpublishing `artifact` asks first.
    func unpublishing(_ artifact: PublishedArtifact) -> DestructiveAction {
        DestructiveAction(
            verb: "Unpublish", object: "artifact", identity: Self.title(artifact), scope: .hub(hub),
            consequences: ["Its latest link and every version link stop working. It stays in its herder thread."],
            irreversible: "Its published versions are deleted from the hub’s storage.",
            perform: {
                do {
                    try await artifacts.unpublish(artifact)
                    return nil
                } catch {
                    return describe(error)
                }
            })
    }

    private func apply() {
        guard let settings = try? draft.settings() else { return }
        applying = true
        Task {
            do {
                try await artifacts.apply(settings)
                error = nil
                // The form shows what the hub kept, as it put it.
                if let loaded = loadedDraft {
                    draft = loaded
                    original = loaded
                }
            } catch {
                self.error = describe(error)
            }
            applying = false
        }
    }
}

/// One check's outcome: a glyph, in colour, then what the hub found.
private struct ProbeRow: View {
    let title: String
    let probe: WebArtifactsProbe

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
            Image(systemName: probe.ok ? "checkmark.circle.fill" : "xmark.circle.fill")
                .foregroundStyle(probe.ok ? Theme.success : Theme.danger)
                .accessibilityLabel(probe.ok ? "Passed" : "Failed")
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(Theme.label).foregroundStyle(Theme.text)
                Text(probe.message).font(Theme.meta).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
        .frame(minHeight: Theme.tallRowHeight)
    }
}

extension Optional where Wrapped == Load<WebArtifactsCheck> {
    /// Whether a check is under way.
    var isAsking: Bool {
        if case .some(.asking) = self { true } else { false }
    }
}
