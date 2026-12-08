import Herder
import SwiftUI

/// What the Activity indicator sums up: how many jobs are listed, how many have not ended, and
/// whether one waits on the user.
struct ActivitySummary: Equatable {
    let total: Int
    let open: Int
    let needsYou: Bool
    let failed: Bool

    init(_ progress: [JobProgress]) {
        total = progress.count
        open = progress.filter { !$0.finished }.count
        needsYou = progress.contains { $0.group == .needsYou }
        failed = progress.contains(where: \.failed)
    }

    var title: String { open > 0 ? "Activity · \(open)" : "Activity" }
}

/// A job as the Activity list shows it.
struct ActivityItem: Identifiable {
    let key: JobKey
    let progress: JobProgress
    let text: JobText
    /// When it ended, once it has.
    var ended: Date?
    /// Whether Fix with AI is offered for it.
    var fixable = false

    var id: JobKey { key }
}

extension Fleet {
    var activitySummary: ActivitySummary { ActivitySummary(activity.keys.map(progress)) }

    /// Every job this device started, oldest first.
    var activityItems: [ActivityItem] {
        activity.keys.map { key in
            let progress = progress(key)
            return ActivityItem(key: key, progress: progress, text: JobText(fleet: self, key: key, progress: progress),
                                ended: activity[key]?.ended, fixable: canFix(key))
        }
    }
}

/// The page header's Activity control, on the Mac and iPad: a ring of the jobs done while some
/// run, its label amber while one needs the user, and the Activity list in a popover. Hidden
/// with no jobs.
struct ActivityChip: View {
    let fleet: Fleet
    @State private var open = false
    @Environment(\.compactActions) private var compact

    var body: some View {
        let summary = fleet.activitySummary
        if summary.total > 0 {
            Button { open.toggle() } label: {
                HStack(spacing: Space.p6) {
                    ActivityRing(summary: summary)
                    if !compact { Text(summary.title).lineLimit(1) }
                }
                .headerControl(tint: summary.needsYou ? Theme.attention : Theme.secondary, selected: open,
                               labelled: !compact)
            }
            .buttonStyle(.plain)
            .help(compact ? summary.title : summary.needsYou ? "A job needs you" : "Installs, logins, sign-ins and updates")
            .accessibilityIdentifier("activity")
            .popover(isPresented: $open, arrowEdge: .bottom) {
                ActivityPanel(fleet: fleet).frame(width: 520)
            }
        }
    }
}

/// The Activity button in an iPhone screen's toolbar, which opens the list as a sheet.
struct ActivityToolbarButton: View {
    let fleet: Fleet
    let open: () -> Void

    var body: some View {
        let summary = fleet.activitySummary
        if summary.total > 0 {
            Button(action: open) {
                HStack(spacing: Space.p4) {
                    ActivityRing(summary: summary)
                    if summary.open > 0 { Text("\(summary.open)").font(Theme.title).monospacedDigit() }
                }
            }
            .accessibilityLabel(summary.title)
            .accessibilityIdentifier("activity")
        }
    }
}

/// The jobs done out of all of them, as a ring; amber while one needs the user, a mark once
/// every one has ended.
struct ActivityRing: View {
    let summary: ActivitySummary

    var body: some View {
        if summary.open == 0 {
            Image(systemName: summary.failed ? Tone.danger.symbol : Tone.success.symbol)
                .foregroundStyle(summary.failed ? Theme.failure : Theme.success)
                .font(Theme.body)
        } else {
            let done = Double(summary.total - summary.open) / Double(max(summary.total, 1))
            ZStack {
                Circle().stroke(Theme.stroke, lineWidth: 2.5)
                Circle().trim(from: 0, to: max(done, 0.08))
                    .stroke(summary.needsYou ? Theme.attention : Theme.running, style: StrokeStyle(lineWidth: 2.5, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            }
            .frame(width: 13, height: 13)
        }
    }
}

/// The Activity list and, in its place, the detail of the job picked: the Mac's popover and the
/// iPhone's sheet.
// screen: activity
struct ActivityPanel: View {
    let fleet: Fleet
    /// Closes the sheet, where there is one to close.
    var close: (() -> Void)?
    @State private var picked: JobKey?
    /// The failed job whose Fix with AI asks before it starts a full-access session.
    @State private var fixing: JobKey?

    var body: some View {
        Group {
            if let picked, fleet.activity[picked] != nil {
                ActivityDetail(fleet: fleet, key: picked) { self.picked = nil }
            } else {
                ActivityList(items: fleet.activityItems, clear: fleet.clearFinished, close: close,
                             open: { picked = $0 }, retry: fleet.retry, fix: { fixing = $0 })
            }
        }
        .fixConfirmation($fixing, fleet: fleet)
    }
}

/// The jobs grouped as Needs you, Running, Queued and Done, with Clear finished.
struct ActivityList: View {
    let items: [ActivityItem]
    let clear: () -> Void
    var close: (() -> Void)?
    let open: (JobKey) -> Void
    let retry: (JobKey) -> Void
    var fix: (JobKey) -> Void = { _ in }
    @Environment(\.touchLayout) private var touch

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.p8) {
                Text("Activity").font(Theme.heading).foregroundStyle(Theme.text)
                Spacer()
                if items.contains(where: \.progress.finished) {
                    Button("Clear Finished", action: clear).buttonStyle(.ghost)
                }
                if let close {
                    Button("Done", action: close).buttonStyle(.secondary)
                }
            }
            .controlSize(.small)
            .padding(.leading, Space.p16)
            .padding(.trailing, Space.p12)
            .frame(minHeight: Theme.headerHeight)
            Rectangle().fill(Theme.stroke).frame(height: 1)
            if items.isEmpty {
                EmptyState(symbol: "clock.arrow.circlepath", title: "No activity",
                           message: "Installs, updates, logins and AWS sign-ins you start show here.")
            }
            // Scrolls only once the jobs outgrow the Mac's popover, or the iPhone's sheet.
            ViewThatFits(in: .vertical) {
                groups
                ScrollView { groups }
            }
            .frame(maxHeight: touch ? .infinity : 560)
        }
        .fixedSize(horizontal: false, vertical: true)
        .layer(.sheet)
    }

    private var groups: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            ForEach(Self.grouped(items), id: \.group) { group, members in
                VStack(alignment: .leading, spacing: Space.p8) {
                    SectionHeader(group.title, count: members.count)
                        .padding(.horizontal, Space.p4)
                    SettingsGroup {
                        ForEach(Array(members.enumerated()), id: \.element.id) { index, item in
                            if index > 0 { RowDivider() }
                            ActivityRow(item: item, open: { open(item.key) }, retry: { retry(item.key) },
                                        fix: { fix(item.key) })
                        }
                    }
                }
            }
        }
        .padding(Space.p16)
    }

    /// The groups that have jobs, in order: Done newest first, the others oldest first.
    nonisolated static func grouped(_ items: [ActivityItem]) -> [(group: JobProgress.Group, members: [ActivityItem])] {
        JobProgress.Group.allCases.compactMap { group in
            var members = items.filter { $0.progress.group == group }
            if group == .done { members.sort { ($0.ended ?? .distantPast) > ($1.ended ?? .distantPast) } }
            return members.isEmpty ? nil : (group, members)
        }
    }
}

/// A job's row: its state mark, title and step or outcome, and the one thing it asks for: open
/// a login, approve a code, retry a failure. The row opens the job's detail.
struct ActivityRow: View {
    let item: ActivityItem
    let open: () -> Void
    let retry: () -> Void
    var fix: () -> Void = {}
    @Environment(\.openURL) private var openURL

    /// The account a login is for, first so it is never the part cut; then the step or
    /// outcome, and when it ended once it has.
    private var subtitle: String {
        var parts = [item.key.identity, item.text.detail].compactMap { $0 }
        if item.progress.finished, !item.progress.failed, let ended = item.ended { parts.append(RelativeTime.text(ended)) }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        let progress = item.progress
        let text = item.text
        DataRow(title: text.title, subtitle: subtitle, open: open) {
            JobGlyph(progress: progress)
        } accessories: {
            if !text.warnings.isEmpty {
                Badge(text.warnings.count == 1 ? "1 warning" : "\(text.warnings.count) warnings",
                      symbol: Tone.warning.symbol, tone: .warning)
            }
            Group {
                switch progress {
                case .running: Button("Open Login", action: open).buttonStyle(.primary)
                case .approve(let device):
                    Button("Approve…") {
                        if let url = URL(string: device.verificationUrl) { openURL(url) }
                    }
                    .buttonStyle(.primary)
                case .failed:
                    if item.fixable { Button("Fix with AI…", systemImage: "sparkles", action: fix).buttonStyle(.ghost) }
                    Button("Retry", action: retry).buttonStyle(.secondary)
                default: EmptyView()
                }
            }
            .controlSize(.small)
        } menu: {
            EmptyView()
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel([text.title, item.key.identity, progress.label].compactMap { $0 }.joined(separator: ", "))
        .accessibilityIdentifier(item.key.accessibilityId(machine: text.machine))
    }
}

/// One job: what it is and where it stands, what it needs from the user or why it failed with
/// the fix, the warnings read out of the vendor's output, then its terminal and its log to
/// copy.
struct ActivityDetail: View {
    let fleet: Fleet
    let key: JobKey
    let back: () -> Void
    @Environment(\.openURL) private var openURL
    /// Set while Fix with AI asks before it starts a full-access session.
    @State private var fixing: JobKey?

    var body: some View {
        let progress = fleet.progress(key)
        let text = JobText(fleet: fleet, key: key, progress: progress)
        let connection = fleet.activity[key]?.connection
        VStack(alignment: .leading, spacing: Space.p16) {
            HStack(spacing: Space.p8) {
                Button("Activity", systemImage: "chevron.left", action: back).buttonStyle(.ghost)
                Spacer()
                if let connection, progress.group != .queued {
                    Button("Copy Log", systemImage: "doc.on.doc") { Clipboard.string = connection.log }
                        .buttonStyle(.ghost)
                }
            }
            .controlSize(.small)
            .padding(.horizontal, -Space.p8)
            VStack(alignment: .leading, spacing: Space.p4) {
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Text(text.title).font(Theme.heading).foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: Space.p8)
                    JobBadge(progress: progress)
                }
                if let identity = key.identity {
                    Text(identity).font(Theme.body).foregroundStyle(Theme.text).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !progress.failed {
                    Text(text.detail).font(Theme.body).foregroundStyle(Theme.secondary)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            actions(progress, text: text)
            ForEach(text.warnings) { WarningCard(warning: $0, machine: text.machine) }
            if let connection, progress.group != .queued {
                TerminalSurface(connection: connection, client: fleet.client, sessionId: nil)
                    .frame(minHeight: 260, maxHeight: 360)
                    .background(.black, in: .rect(cornerRadius: Radius.md))
                    .clipShape(.rect(cornerRadius: Radius.md))
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("job-terminal")
            }
        }
        .padding(Space.p16)
        .layer(.sheet)
    }

    @ViewBuilder private func actions(_ progress: JobProgress, text: JobText) -> some View {
        switch (key.kind, progress) {
        case (_, .approve(let device)):
            Callout(tone: .warning, title: "Approve code \(device.userCode) in the browser") {
                Button("Approve in Browser") {
                    if let url = URL(string: device.verificationUrl) { openURL(url) }
                }
                .buttonStyle(.primary)
                CopyButton(text: device.userCode)
            }
        case (.add, .running), (.relogin, .running):
            HStack(spacing: Space.p8) {
                Text("Finish the provider’s login in the terminal below.").font(Theme.meta).foregroundStyle(Theme.tertiary)
                Spacer()
                CancelLoginButton(fleet: fleet, key: key)
            }
        case (_, .needsNewerHerder):
            Callout(tone: .danger, title: "The herder on \(text.machine) is too old to set up a hub from here",
                    message: "Run this on \(text.machine). It prints the link that adds the hub to your fleet.") {
                HubInstallCommand()
            }
        case (.updateHerder, .waitingForTurns):
            HStack(spacing: Space.p8) {
                Text("Updating now ends the running turns.").font(Theme.meta).foregroundStyle(Theme.tertiary)
                Spacer()
                Button("Update Now") { fleet.updateHerder(on: key.hostId, when: .now) }
                    .buttonStyle(.secondary).controlSize(.small)
            }
        case (_, .failed):
            Callout(tone: .danger, title: text.detail,
                    message: fleet.activity[key]?.connection == nil ? "" : "The log below shows what it printed.") {
                Button("Retry", systemImage: "arrow.clockwise") { fleet.retry(key) }.buttonStyle(.primary)
                if fleet.canFix(key) {
                    Button("Fix with AI…", systemImage: "sparkles") { fixing = key }
                        .buttonStyle(.secondary)
                        .fixConfirmation($fixing, fleet: fleet)
                }
            }
        default:
            EmptyView()
        }
    }
}

/// A warning the vendor printed, with its fix as a command to copy and run on `machine`.
struct WarningCard: View {
    let warning: VendorWarning
    let machine: String

    var body: some View {
        Callout(tone: .warning, title: warning.title,
                message: warning.fix == nil ? warning.detail : "\(warning.detail) To fix it, run this on \(machine):") {
            if let fix = warning.fix {
                Text(fix).font(Theme.monoSmall).foregroundStyle(Theme.text).textSelection(.enabled)
                CopyButton(text: fix)
            }
        }
    }
}

/// A job's title, detail line and warnings.
struct JobText {
    let machine: String
    let title: String
    let detail: String
    var warnings: [VendorWarning] = []
}

extension JobText {
    /// From what the fleet knows of the job.
    @MainActor init(fleet: Fleet, key: JobKey, progress: JobProgress) {
        let job = fleet.activity[key]
        let found = fleet.machines.first { $0.hostId == key.hostId }
        let machine = found?.name ?? key.hostId
        let provider: Provider = switch key.kind {
        case .install(let provider): provider
        case .add: job?.connection?.account?.provider ?? ""
        case .relogin(let id): found?.accounts.first { $0.accountId == id }?.provider ?? ""
        case .awsSignIn, .hub, .updateHerder: ""
        }
        // Read once the installer has ended: its output is whole then, and it is not read again
        // on every redraw while it streams.
        let warnings = if key.isInstall, progress.finished, let log = job?.connection?.log { VendorWarning.read(log, provider: provider) }
            else { [VendorWarning]() }
        self.init(machine: machine,
                  title: key.title(machine: machine, provider: provider, progress: progress, updating: job?.before != nil),
                  detail: progress.detail(machine: machine, before: job?.before), warnings: warnings)
    }
}

extension Fleet {
    /// `hostId`'s name, or the id while the machine is not listed.
    func machineName(_ hostId: HostId) -> String {
        machines.first { $0.hostId == hostId }?.name ?? hostId
    }
}

extension JobKey {
    /// The row's id for UI tests: `job-install-claude-devbox`.
    func accessibilityId(machine: String) -> String {
        switch kind {
        case .install(let provider): "job-install-\(provider)-\(machine)"
        case .add(let id): "job-add-\(id)-\(machine)"
        case .relogin(let id): "job-relogin-\(id)-\(machine)"
        case .awsSignIn(let profile): "job-aws-\(profile)-\(machine)"
        case .hub: "job-hub-\(machine)"
        case .updateHerder: "job-herder-\(machine)"
        }
    }
}

/// A job's state as the session's state mark, so a job and a session that stand alike look
/// alike: amber when it needs the user, the running pulse, a dashed ring while queued, then a
/// check, a cross, or an empty ring for one stopped.
struct JobGlyph: View {
    let progress: JobProgress

    var body: some View {
        StatusGlyph(state: progress.state, size: 8)
    }
}

/// A job's progress as a status badge: a coloured dot and its short outcome.
struct JobBadge: View {
    let progress: JobProgress

    var body: some View {
        Badge(progress.label, tone: progress.tone, dot: true)
    }
}

extension JobProgress {
    /// The session state that looks as this does.
    var state: SessionState {
        switch group {
        case .needsYou: .needsYou
        case .running: .running
        case .queued: .waiting
        case .done: failed ? .error : self == .ended ? .idle : .done
        }
    }

    var tone: Tone {
        switch self {
        case .queued, .ended: .neutral
        case .starting, .installing, .settingUpHub, .claimingHub, .waitingForTurns, .downloading, .restarting: .info
        case .running, .approve: .warning
        case .added, .signedIn, .installed, .updated, .upToDate, .hubReady: .success
        case .failed, .needsNewerHerder: .danger
        }
    }
}

/// Cancels a running login, once asked to confirm: closes its terminal on the machine, which
/// hangs up the provider's login, so it adds no account. The question names the login and the
/// machine, and says what is lost.
struct CancelLoginButton: View {
    let fleet: Fleet
    let key: JobKey
    @State private var confirming = false

    private var subject: String {
        switch key.kind {
        case .add(let id), .relogin(let id): id
        case .install(let provider): ModelCatalog.providerName(provider)
        case .awsSignIn(let profile): profile
        case .hub: "the hub"
        case .updateHerder: "herder"
        }
    }

    var body: some View {
        let machine = fleet.machineName(key.hostId)
        Button("Cancel Login") { confirming = true }
            .buttonStyle(.secondary)
            .controlSize(.small)
            // The terminal has an id once the machine opened it.
            .disabled(fleet.activity[key]?.connection?.terminalId == nil)
            .accessibilityLabel("Cancel Login \(subject)")
            .confirmationDialog("Cancel the login of \(subject) on \(machine)?", isPresented: $confirming,
                                titleVisibility: .visible) {
                Button("Cancel Login", role: .destructive) {
                    Task { await cancel() }
                }
                Button("Keep Running", role: .cancel) {}
            } message: {
                Text(key.kind == .relogin(subject)
                     ? "\(machine) closes the login’s terminal. \(subject) keeps the login it has now."
                     : "\(machine) closes the login’s terminal and does not add \(subject). You can start the login again.")
            }
    }

    private func cancel() async {
        do {
            try await fleet.cancelLogin(key)
        } catch {
            fleet.toast = .failure("Could not cancel the login of \(subject) on \(fleet.machineName(key.hostId))", error)
        }
    }
}

/// The Activity list as a sheet, opened from an iPhone screen's toolbar.
struct ActivitySheet: View {
    let fleet: Fleet
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ActivityPanel(fleet: fleet) { dismiss() }
            .frame(maxHeight: .infinity, alignment: .top)
            .layer(.sheet)
    }
}
