import Herder
import SwiftUI

/// Why a machine's bots are not listed, as one callout: its herder is too old for bots, which
/// updating it fixes, or it refused to list them.
struct BotsNote: View {
    let fleet: Fleet
    let hostId: HostId
    let text: String
    /// Whether the machine's herder is too old, which updating it fixes.
    let outdated: Bool

    init?(fleet: Fleet, machine: Machine, bots: MachineBots) {
        guard let line = Self.line(machine: machine.name, bots: bots) else { return nil }
        self.fleet = fleet
        hostId = machine.hostId
        (text, outdated) = line
    }

    /// The note's line, and whether the machine's herder is too old; `nil` when it listed its
    /// bots.
    static func line(machine: String, bots: MachineBots) -> (text: String, outdated: Bool)? {
        guard case .failed(let why) = bots.bots else { return nil }
        let text = bots.outdated ? "\(machine) runs an older herder; bots need \(botsRelease)." : "\(machine) did not list its bots: \(why)"
        return (text, bots.outdated)
    }

    var body: some View {
        if outdated {
            Callout(tone: .warning, title: text) { HerderUpdateButton(fleet: fleet, hostId: hostId) }
        } else {
            Callout(.danger, title: text)
        }
    }
}

/// A button that copies `text`, and says so for a moment.
struct CopyPill: View {
    let title: String
    let text: String
    var prominent = false
    @State private var copied = false

    var body: some View {
        Button {
            Clipboard.string = text
            copied = true
        } label: {
            Label(copied ? "Copied" : title, systemImage: copied ? "checkmark" : "doc.on.doc")
        }
        .buttonStyle(HerderButtonStyle(prominent ? .primary : .secondary))
        .controlSize(.small)
        .fixedSize()
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

/// A bot in a list: its chat's logo, its name, the people it answers and its default project,
/// then how its connection stands.
struct BotRow: View {
    let bot: Bot
    let status: BotStatus?
    /// Its default project's name; `nil` for chats.
    let project: String?
    let open: () -> Void

    var body: some View {
        DataRow(title: bot.name, subtitle: [bot.kind.label, BotPage.people(bot.allow.count), project ?? "Chats"]
            .joined(separator: " · "), open: open) {
            IntegrationLogo(integration: Integration.of(bot.kind), size: 28)
        } accessories: {
            if let status {
                StatusChip(text: status.state.label, urgency: status.state.urgency)
            }
        }
        .accessibilityIdentifier("bot-\(bot.botId)")
    }
}

extension Fleet {
    /// A project's name, as its group lists it, or its id.
    func projectName(_ projectId: ProjectId) -> String {
        lists.projects.first { $0.projectId == projectId }?.name ?? projectId
    }
}

/// Adds a bot in four short steps: where it runs and its kind, its name, the chat's app to
/// create, then its tokens. It starts on `kind`, the integration it was installed from.
// screen: add-bot
struct AddBotSheet: View {
    let fleet: Fleet
    @State private var setup: BotSetup
    @Environment(\.dismiss) private var dismiss

    init(fleet: Fleet, kind: BotKind) {
        self.fleet = fleet
        let setup = BotSetup(fleet: fleet)
        setup.kind = kind
        _setup = State(initialValue: setup)
    }

    var body: some View {
        SheetScaffold(title: "Add Bot", height: 600, hint: "Tokens go straight to the hub; herder never shows them again.") {
            AddBotForm(setup: setup)
        } footer: {
            Spacer()
            ActionButton(title: setup.actionTitle, style: .primary) {
                if await setup.save() { dismiss() }
            }
            .frame(width: 220)
            .disabled(setup.sending || setup.hostId == nil)
            .keyboardShortcut(.defaultAction)
        }
        .task { await setup.check(BotTarget.all(fleet.machines)) }
    }
}

/// The add-bot steps, on a `BotSetup` alone so they can be drawn without a fleet.
struct AddBotForm: View {
    @Bindable var setup: BotSetup
    @State private var showsManifest = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        NumberedStep(number: 1, title: "Machine and chat") {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Space.p8) { machinePicker; kindPicker }
                VStack(alignment: .leading, spacing: Space.p8) { machinePicker; kindPicker }
            }
            if setup.hostId == nil, let problem = setup.targets.first?.problem {
                Callout(.warning, title: setup.targets.count == 1 ? problem : "No machine can run a bot now",
                        message: setup.targets.count == 1 ? "" : "\(setup.targets[0].name): \(problem)")
            }
        }
        NumberedStep(number: 2, title: "Name") {
            TextInput(placeholder: setup.machineName ?? "trash-can", text: $setup.name).accessibilityIdentifier("bot-name")
        }
        if setup.kind == .slack {
            NumberedStep(number: 3, title: "Create the Slack app") {
                Text("Create an app from this manifest at api.slack.com, then install it to your workspace.")
                    .font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Space.p8) {
                    CopyPill(title: "Copy manifest", text: BotSetup.slackManifest(name: setup.botName))
                    Button("Open api.slack.com", systemImage: "arrow.up.right") { BotSetup.slackAppsURL.map { openURL($0) } }
                        .buttonStyle(.secondary)
                        .controlSize(.small)
                }
                DisclosureGroup(isExpanded: $showsManifest) {
                    ManifestBox(text: BotSetup.slackManifest(name: setup.botName)).padding(.top, Space.p6)
                } label: {
                    Text("Show manifest").font(Theme.body).foregroundStyle(Theme.secondary)
                }
                .tint(Theme.secondary)
            }
            NumberedStep(number: 4, title: "Tokens") {
                FormField(label: "Bot token", help: "OAuth & Permissions › Bot User OAuth Token") {
                    TextInput(placeholder: "xoxb-…", text: $setup.botToken.text, mono: true, secure: true)
                        .accessibilityIdentifier("bot-token")
                }
                FormField(label: "App-level token", help: "Basic Information › App-Level Tokens, with connections:write") {
                    TextInput(placeholder: "xapp-…", text: $setup.appToken.text, mono: true, secure: true)
                        .accessibilityIdentifier("bot-app-token")
                }
            }
        } else {
            NumberedStep(number: 3, title: "Create the Telegram bot") {
                Text("Message @BotFather, send /newbot and follow its questions.")
                    .font(Theme.body).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Button("Open @BotFather", systemImage: "arrow.up.right") { BotSetup.botFatherURL.map { openURL($0) } }
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .fixedSize()
            }
            NumberedStep(number: 4, title: "Token") {
                FormField(label: "Bot token", help: "The token @BotFather sends once the bot is made") {
                    TextInput(placeholder: "123456:ABC…", text: $setup.botToken.text, mono: true, secure: true)
                        .accessibilityIdentifier("bot-token")
                }
            }
        }
        if let error = setup.error {
            Callout(.danger, title: "Couldn’t add the bot", message: error).accessibilityIdentifier("bot-error")
        }
    }

    /// The machine to run it, as a menu of every paired machine, those that can't with why.
    private var machinePicker: some View {
        Menu {
            ForEach(setup.targets) { target in
                Button { setup.hostId = target.hostId } label: {
                    Text(target.name)
                    if let problem = target.problem { Text(problem) }
                }
                .disabled(target.problem != nil)
            }
        } label: {
            HStack(spacing: Space.p6) {
                Image(systemName: "desktopcomputer").foregroundStyle(Theme.tertiary)
                Text(setup.targets.first { $0.hostId == setup.hostId }?.name ?? (setup.targets.isEmpty ? "Checking machines…" : "No machine"))
                    .foregroundStyle(setup.hostId == nil ? Theme.tertiary : Theme.text)
                    .lineLimit(1)
                Spacer(minLength: Space.p6)
                Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(Theme.tertiary)
            }
            .frame(minWidth: 176)
        }
        .menuStyle(.button)
        .buttonStyle(.secondary)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel("Machine")
        .accessibilityIdentifier("bot-machine")
    }

    /// Slack or Telegram.
    private var kindPicker: some View {
        Picker("Chat", selection: $setup.kind) {
            ForEach([BotKind.slack, .telegram], id: \.self) { Text($0.label).tag($0) }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .frame(width: 190)
    }
}

/// The app manifest, selectable.
private struct ManifestBox: View {
    let text: String

    var body: some View {
        ScrollView {
            TranscriptText(text, style: .caption, monospaced: true, color: Theme.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Theme.cellPadding)
        }
        .frame(maxHeight: 200)
        .surface(radius: Radius.md)
    }
}

/// A machine's bots on its page, each opening as its own page.
struct MachineBotsSection: View {
    let fleet: Fleet
    let machine: Machine
    @State private var bots: MachineBots
    @Environment(\.pages) private var pages

    init(fleet: Fleet, machine: Machine) {
        self.fleet = fleet
        self.machine = machine
        _bots = State(initialValue: MachineBots(fleet: fleet, hostId: machine.hostId))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Bots", count: bots.list.isEmpty ? nil : bots.list.count)
            if let note = BotsNote(fleet: fleet, machine: machine, bots: bots) {
                note
            } else {
                SettingsGroup {
                    if bots.list.isEmpty {
                        EmptyRow(text: "No bots. Add one from Integrations.")
                    }
                    ForEach(Array(bots.list.enumerated()), id: \.element.botId) { index, bot in
                        if index > 0 { RowDivider() }
                        BotRow(bot: bot, status: bots.statuses[bot.botId],
                               project: bot.defaults.projectId.map { fleet.projectName($0) }) {
                            pages.open(.bot(hostId: machine.hostId, botId: bot.botId))
                        }
                    }
                }
            }
        }
        .task { await bots.reload() }
    }
}

/// A session's linked chat thread, as a small badge that opens it, when the chat gave a link.
struct ThreadBadge: View {
    let threads: [ThreadLink]

    var body: some View {
        if let thread = threads.last {
            let badge = Badge(thread.kind.label, symbol: "bubble.left.and.text.bubble.right")
            if let url = thread.url.flatMap(URL.init) {
                Link(destination: url) { badge }
                    .buttonStyle(.plain)
                    .help("Open the linked \(thread.kind.label) thread")
            } else {
                badge.help("Linked to a \(thread.kind.label) thread")
            }
        }
    }
}
