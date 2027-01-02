import Foundation
import Herder
import SwiftUI

/// What a machine is doing, as its hub last heard it (docs/specs/machine-workload.md): the
/// host's own sample (`FleetHost.stats`), which a hub keeps after the host goes offline, and
/// whether the hub hears from it now. A machine whose daemon or hub predates stats has none,
/// and then shows no figures, never zeros.
struct MachineWorkload: Hashable {
    let stats: HostStats?
    /// Whether a hub hears from the machine now; the figures are its last known otherwise.
    let online: Bool
    let lastSeen: Date?

    /// What the hubs among `machines` say of `hostId`, from one hub's listing taken whole: one
    /// that hears from it now first, then the newest sample, then the latest seen, as Linux's
    /// `workload::host`. Mixing listings would show one hub's stale figures as another's live
    /// ones. `nil` when no hub lists it.
    static func of(_ hostId: HostId, among machines: [Machine]) -> MachineWorkload? {
        let hosts = machines.filter(\.isHub).flatMap(\.hosts).filter { $0.hostId == hostId }
        guard let host = hosts.max(by: { rank($0) < rank($1) }) else { return nil }
        return MachineWorkload(stats: host.stats, online: host.online, lastSeen: Timestamp.date(host.lastSeen))
    }

    /// A listing's place: online, then sampled at (none lowest), then last seen.
    private static func rank(_ host: FleetHost) -> (Int, Date, Date) {
        (host.online ? 1 : 0, host.stats.flatMap { Timestamp.date($0.sampledAt) } ?? .distantPast,
         Timestamp.date(host.lastSeen) ?? .distantPast)
    }

    /// The figures the Machines row shows: only while the hub hears from the machine, as an
    /// offline machine's would be stale.
    var current: HostStats? { online ? stats : nil }

    /// When the figures were taken.
    var sampledAt: Date? { stats.flatMap { Timestamp.date($0.sampledAt) } }

    // MARK: Words

    /// Why the host says it is overloaded, in a few words.
    static func warning(_ warning: HostWarning) -> String {
        switch warning {
        case .load: "High load"
        case .swap: "Low memory"
        case .disk: "Disk almost full"
        case .unknown: "Overloaded"
        }
    }

    /// Why the host is overloaded as a row says it, in a line: its first reason, as the host
    /// orders them; the page says every one. `nil` with none.
    static func reason(_ warnings: [HostWarning]) -> String? {
        warnings.first.map(warning)
    }

    /// "High load · Disk almost full"; `nil` with none.
    static func warnings(_ warnings: [HostWarning]) -> String? {
        var said: [String] = []
        for text in warnings.map(warning) where !said.contains(text) { said.append(text) }
        return said.isEmpty ? nil : said.joined(separator: " · ")
    }

    /// How long ago a machine was last seen: "12m ago", "3h ago", "just now".
    static func ago(_ date: Date, now: Date) -> String {
        let age = Timestamp.age(date, now: now)
        return age == "now" ? "just now" : "\(age) ago"
    }

    /// "1 agent", "3 agents".
    static func agents(_ count: Int) -> String { count == 1 ? "1 agent" : "\(count) agents" }

    /// "34%".
    static func percent(_ value: Double) -> String { "\(Int(min(max(value, 0), 100).rounded()))%" }

    /// The share of memory in use, 0 to 100.
    static func memoryPercent(_ stats: HostStats) -> Double {
        stats.memoryTotalBytes == 0 ? 0 : 100 * Double(stats.memoryUsedBytes) / Double(stats.memoryTotalBytes)
    }

    /// "38% · 12.1 / 32 GB": the share in use, then used and total.
    static func memoryShare(_ stats: HostStats) -> String {
        "\(percent(memoryPercent(stats))) · \(memory(stats))"
    }

    /// "12.1 / 32 GB": used to a tenth, the total as round as it is.
    static func memory(_ stats: HostStats) -> String {
        "\(gigabytes(stats.memoryUsedBytes, tenths: true)) / \(gigabytes(stats.memoryTotalBytes)) GB"
    }

    /// "1.2 · 0.9 · 0.7": the 1, 5 and 15 minute load averages; whole from 10 up ("50 · 48 · 41").
    static func load(_ stats: HostStats) -> String {
        [stats.load1m, stats.load5m, stats.load15m].map { value in
            value >= 10 ? "\(Int(value.rounded()))" : String(format: "%.1f", value)
        }
        .joined(separator: " · ")
    }

    /// "24 cores".
    static func cores(_ count: UInt32) -> String { count == 1 ? "1 core" : "\(count) cores" }

    /// "1.2 GB of 8 GB" used; "1.2 GB" where the system sizes swap as it goes and says no total;
    /// "None" with none in use.
    static func swap(_ stats: HostStats) -> String {
        if stats.swapUsedBytes == 0 && stats.swapTotalBytes == 0 { return "None" }
        let used = size(stats.swapUsedBytes)
        return stats.swapTotalBytes > 0 ? "\(used) of \(size(stats.swapTotalBytes))" : used
    }

    /// "120 GB free of 500 GB", on the volume that holds the worktrees.
    static func disk(_ stats: HostStats) -> String {
        "\(size(stats.diskFreeBytes)) free of \(size(stats.diskTotalBytes))"
    }

    /// "3 days", "5 hours", "12 minutes": the largest whole unit; "Under a minute" before one.
    static func uptime(_ seconds: UInt64) -> String {
        if seconds < 60 { return "Under a minute" }
        let (unit, length): (String, UInt64) = switch seconds {
        case 86_400...: ("day", 86_400)
        case 3600...: ("hour", 3600)
        default: ("minute", 60)
        }
        let count = seconds / length
        return count == 1 ? "1 \(unit)" : "\(count) \(unit)s"
    }

    /// "820 MB", "9 GB", "120 GB", "1.8 TB", in binary units as the system reports memory.
    static func size(_ bytes: UInt64) -> String {
        let gib = Double(bytes) / Double(1 << 30)
        if gib < 1 { return "\(Int((Double(bytes) / Double(1 << 20)).rounded())) MB" }
        if gib >= 1024 { return String(format: "%.1f TB", gib / 1024) }
        return "\(gigabytes(bytes)) GB"
    }

    /// The gibibytes in `bytes`: whole from 100 up or when within a twentieth of whole, else to
    /// a tenth; always to a tenth below 100 with `tenths`.
    private static func gigabytes(_ bytes: UInt64, tenths: Bool = false) -> String {
        let value = Double(bytes) / Double(1 << 30)
        if value >= 100 || (!tenths && abs(value - value.rounded()) < 0.05) { return "\(Int(value.rounded()))" }
        return String(format: "%.1f", value)
    }
}

/// A machine's CPU and memory over the last ten minutes, kept on this device as its hub's
/// samples arrive: the hub sends only the latest, every 15 seconds. Samples are kept oldest
/// first, each once, and only while within `span` of the newest, at most `capacity` of them.
struct WorkloadHistory: Equatable {
    struct Sample: Equatable {
        let at: Date
        /// CPU in use, 0 to 100.
        let cpu: Double
        /// Memory in use, 0 to 100.
        let memory: Double
    }

    /// How far back the samples kept go: ten minutes.
    static let span: TimeInterval = 600
    /// How far apart the oldest and newest of a full history are, which a line spans edge to
    /// edge: 39 intervals of 15 seconds.
    static let width: TimeInterval = 585
    /// Ten minutes of samples, one every 15 seconds.
    static let capacity = 40
    /// A wait between samples longer than this, three missed, breaks the line.
    static let gap: TimeInterval = 60

    private(set) var samples: [Sample] = []

    /// Adds `stats` when it was sampled after the newest kept, and drops what falls out of the
    /// last ten minutes; `false` when it adds nothing.
    @discardableResult mutating func append(_ stats: HostStats) -> Bool {
        guard let at = Timestamp.date(stats.sampledAt), samples.last.map({ at > $0.at }) ?? true else { return false }
        samples.append(Sample(at: at, cpu: stats.cpuPercent, memory: MachineWorkload.memoryPercent(stats)))
        samples.removeAll { at.timeIntervalSince($0.at) >= Self.span }
        if samples.count > Self.capacity { samples.removeFirst(samples.count - Self.capacity) }
        return true
    }

    /// Whether there is a line to draw: two samples at least.
    var drawable: Bool { samples.count >= 2 }

    var cpu: [(at: Date, value: Double)] { samples.map { ($0.at, $0.cpu) } }
    var memory: [(at: Date, value: Double)] { samples.map { ($0.at, $0.memory) } }

    /// `histories` with each sample the hubs among `machines` give of a machine they hear from
    /// now (`MachineWorkload.of`) added.
    static func recording(_ machines: [Machine], into histories: [HostId: WorkloadHistory]) -> [HostId: WorkloadHistory] {
        var histories = histories
        let hosts = Set(machines.filter(\.isHub).flatMap(\.hosts).map(\.hostId))
        for hostId in hosts {
            guard let stats = MachineWorkload.of(hostId, among: machines)?.current else { continue }
            histories[hostId, default: WorkloadHistory()].append(stats)
        }
        return histories
    }
}

/// A session running a turn on a machine now, as its page's Agents working lists it.
struct WorkingSession: Hashable, Identifiable {
    var id: SessionKey { key }
    /// The copy the lists show, which opens it.
    let key: SessionKey
    let title: String
    let project: String
    let provider: Provider?
    /// When its turn started; `nil` until its events have loaded.
    let since: Date?

    /// "herder · Claude": its project and provider, whichever are known.
    var detail: String {
        [project.isEmpty ? nil : project, provider.map(ModelCatalog.providerName)]
            .compactMap(\.self).joined(separator: " · ")
    }
}

/// A machine page's Workload: why it is overloaded in a line of the warning colour, then CPU and
/// memory over the last ten minutes as two lines, then load average with its cores, swap, free
/// disk on its worktree volume and uptime as plain rows. For a machine its hub no longer hears
/// from, when it was last seen and the figures it last sent, titled as last known, without the
/// lines.
// screen: machine-workload
struct WorkloadSection: View {
    let workload: MachineWorkload
    var history = WorkloadHistory()

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader(workload.online ? "Workload" : "Last known workload")
            if let stats = workload.stats, let warnings = MachineWorkload.warnings(stats.warnings) {
                // Readings in words; only a full disk, which a person must clear, takes the dot.
                HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                    if stats.warnings.contains(.disk) {
                        Circle().fill(Theme.attention).frame(width: 7, height: 7)
                    }
                    Text(warnings).font(Theme.body).foregroundStyle(Theme.secondary)
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("workload-warnings")
            }
            if workload.online, let stats = workload.stats {
                Text("Last 10 minutes").font(Theme.meta).foregroundStyle(Theme.secondary)
                    .padding(.top, Space.p4)
                SettingsGroup {
                    trend("CPU", MachineWorkload.percent(stats.cpuPercent), history.cpu)
                    if stats.memoryTotalBytes > 0 {
                        RowDivider()
                        trend("Memory", MachineWorkload.memoryShare(stats), history.memory)
                    }
                }
            }
            SettingsGroup {
                if !workload.online {
                    row("Last seen", workload.lastSeen.map { RelativeTime.text($0) } ?? "—")
                }
                if let stats = workload.stats {
                    if !workload.online {
                        RowDivider()
                        row("CPU", MachineWorkload.percent(stats.cpuPercent))
                        if stats.memoryTotalBytes > 0 {
                            RowDivider()
                            row("Memory", MachineWorkload.memoryShare(stats))
                        }
                        RowDivider()
                    }
                    row("Load average", MachineWorkload.load(stats), hint: MachineWorkload.cores(stats.cpuCores))
                    RowDivider()
                    row("Swap", MachineWorkload.swap(stats))
                    RowDivider()
                    row("Disk", MachineWorkload.disk(stats), hint: "Where its worktrees are",
                        warns: stats.warnings.contains(.disk))
                    RowDivider()
                    row("Uptime", MachineWorkload.uptime(stats.uptimeSecs))
                }
            }
        }
    }

    /// A share over the last ten minutes: its name and the value now over a full-width grey line.
    /// Only the value until two samples have come in.
    private func trend(_ label: String, _ value: String, _ points: [(at: Date, value: Double)]) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            HStack(alignment: .firstTextBaseline) {
                Text(label).font(Theme.label).foregroundStyle(Theme.text)
                Spacer(minLength: Space.p12)
                Text(value).font(Theme.body.monospacedDigit())
                    .foregroundStyle(Theme.secondary)
                    .lineLimit(1)
                    .textSelection(.enabled)
            }
            if points.count >= 2 {
                Sparkline(points: points, tint: Theme.secondary)
                    .frame(height: 32)
            }
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
        .accessibilityElement(children: .combine)
    }

    /// A figure as a plain row: its name, and the value at the trailing edge in secondary
    /// text, after the attention dot while the host warns of it.
    private func row(_ label: String, _ value: String, hint: String = "", warns: Bool = false) -> some View {
        SettingRow(label: label, hint: hint) {
            HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                if warns { Circle().fill(Theme.attention).frame(width: 7, height: 7) }
                // A figure reads whole: the label beside it gives way first.
                Text(value).font(Theme.body.monospacedDigit()).foregroundStyle(Theme.secondary)
                    .lineLimit(1)
                    .fixedSize()
                    .textSelection(.enabled)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// A machine page's Agents working: each session running a turn there, with its project,
/// provider and how long the turn has run; a row opens the session.
// screen: machine-agents
struct AgentsWorkingSection: View {
    let sessions: [WorkingSession]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Agents working", count: sessions.isEmpty ? nil : sessions.count)
            SettingsGroup {
                if sessions.isEmpty {
                    Text("No agent is working here now.")
                        .font(Theme.body).foregroundStyle(Theme.secondary)
                        .frame(maxWidth: .infinity, minHeight: Theme.rowHeight, alignment: .leading)
                        .padding(.horizontal, Theme.cellPadding)
                } else {
                    ForEach(Array(sessions.enumerated()), id: \.element.id) { index, session in
                        if index > 0 { RowDivider() }
                        DataRow(title: session.title, subtitle: session.detail,
                                open: { AppCommands.shared.send(.openSession(session.key)) }) {
                            StatusGlyph(state: .running, size: 8, pulses: false)
                        } accessories: {
                            if let since = session.since {
                                TimelineView(.periodic(from: .now, by: 30)) { context in
                                    Text(Elapsed.text(context.date.timeIntervalSince(since)))
                                        .font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                                }
                                .help("Its turn has run this long")
                            }
                        }
                        .accessibilityIdentifier("agents-working.\(session.key.sessionId)")
                    }
                }
            }
        }
    }
}
