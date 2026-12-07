import Foundation
import Herder
import Observation
import SwiftUI

/// What each of a hub's logins was used for over a period, on every machine, as the hub adds
/// it up from the sessions its hosts replicate: one row per login, each with its machines,
/// models and days.
struct HubUsageReport: Equatable {
    /// A machine, model or day of a login, with what it used there.
    struct Part: Equatable, Identifiable {
        let id: String
        let name: String
        var amount = UsageAmount()
    }

    struct Login: Equatable, Identifiable {
        var id: String { pin }
        let pin: String
        let provider: Provider
        /// The owner's name for it, else its email; its pin once the hub no longer holds it.
        let title: String
        /// The login as the hub lists it now; nil for one it no longer holds.
        let login: ProviderLogin?
        var amount = UsageAmount()
        var limitHits: UInt64 = 0
        var failoversOut: UInt64 = 0
        var failoversIn: UInt64 = 0
        /// Most expensive first.
        var machines: [Part] = []
        var models: [Part] = []
        /// Newest first.
        var days: [Part] = []
    }

    /// Every login the hub holds, and any other with usage in the period; most expensive first,
    /// then by title.
    let logins: [Login]

    init(totals: [HubUsageTotal], failovers: [HubFailoverTotal], logins: [ProviderLogin], hostNames: [HostId: String]) {
        var rows: [String: Login] = [:]
        for login in logins {
            rows[login.pin] = Login(pin: login.pin, provider: login.provider, title: HubLogins.title(login, among: logins), login: login)
        }
        var machines: [String: [String: Part]] = [:]
        var models: [String: [String: Part]] = [:]
        var days: [String: [String: Part]] = [:]
        for total in totals {
            let pin = total.pin
            rows[pin, default: Login(pin: pin, provider: total.usage.provider, title: pin, login: nil)].amount.add(total.usage)
            machines[pin, default: [:]][total.hostId, default: Part(id: total.hostId, name: hostNames[total.hostId] ?? total.hostId)]
                .amount.add(total.usage)
            let model = total.usage.model.isEmpty ? "Default" : total.usage.model
            models[pin, default: [:]][model, default: Part(id: model, name: model)].amount.add(total.usage)
            days[pin, default: [:]][total.day, default: Part(id: total.day, name: Self.day(total.day))].amount.add(total.usage)
        }
        for failover in failovers {
            let pin = failover.pin
            guard rows[pin] != nil else { continue }
            rows[pin]?.limitHits += failover.failovers.limitHits
            rows[pin]?.failoversOut += failover.failovers.failoversOut
            rows[pin]?.failoversIn += failover.failovers.failoversIn
        }
        for pin in rows.keys {
            rows[pin]?.machines = Self.costliest(machines[pin])
            rows[pin]?.models = Self.costliest(models[pin])
            rows[pin]?.days = (days[pin] ?? [:]).values.sorted { $0.id > $1.id }
        }
        self.logins = rows.values.sorted { a, b in
            if a.amount.costUsd != b.amount.costUsd { return a.amount.costUsd > b.amount.costUsd }
            if a.amount.tokens != b.amount.tokens { return a.amount.tokens > b.amount.tokens }
            return a.title.localizedStandardCompare(b.title) == .orderedAscending
        }
    }

    private static func costliest(_ parts: [String: Part]?) -> [Part] {
        (parts ?? [:]).values.sorted { a, b in
            if a.amount.costUsd != b.amount.costUsd { return a.amount.costUsd > b.amount.costUsd }
            if a.amount.tokens != b.amount.tokens { return a.amount.tokens > b.amount.tokens }
            return a.name.localizedStandardCompare(b.name) == .orderedAscending
        }
    }

    /// A UTC day, `2026-11-26`, as "Thu 26 Nov".
    static func day(_ day: String) -> String {
        let parse = DateFormatter()
        parse.locale = Locale(identifier: "en_US_POSIX")
        parse.timeZone = TimeZone(identifier: "UTC")
        parse.dateFormat = "yyyy-MM-dd"
        guard let date = parse.date(from: day) else { return day }
        let show = DateFormatter()
        show.locale = Locale(identifier: "en_GB")
        show.timeZone = TimeZone(identifier: "UTC")
        show.dateFormat = "EEE d MMM"
        return show.string(from: date)
    }

    /// "Fallback · 3 limit hits · 2 sessions moved to other logins": what stood out about
    /// `login`; nil when nothing did.
    static func limits(_ login: Login) -> String? {
        var parts: [String] = []
        if login.login?.fallback == true { parts.append("Fallback") }
        if login.limitHits > 0 { parts.append("\(login.limitHits) limit hit\(login.limitHits == 1 ? "" : "s")") }
        let out = login.failoversOut
        if out > 0 { parts.append("\(sessions(out)) moved to other logins") }
        let into = login.failoversIn
        if into > 0 { parts.append("\(sessions(into)) moved here from other logins") }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private static func sessions(_ count: UInt64) -> String { "\(count) session\(count == 1 ? "" : "s")" }
}

/// A hub's answer to what its logins used over a period, asked again when the period changes.
@MainActor @Observable
final class HubUsage {
    typealias Send = HubLogins.Send

    struct Answer: Equatable {
        let totals: [HubUsageTotal]
        let failovers: [HubFailoverTotal]
    }

    let hub: HostId
    private let send: Send
    var period: UsagePeriod = .week
    private(set) var answer: Load<Answer> = .asking

    init(hub: HostId, send: @escaping Send) {
        self.hub = hub
        self.send = send
    }

    convenience init(fleet: Fleet, hub: HostId) {
        let client = fleet.client
        self.init(hub: hub) { try await client.send(hostId: hub, command: $0) }
    }

    /// The periods the dashboard offers.
    static let periods: [UsagePeriod] = [.day, .week, .thirtyDays]

    func reload() async {
        do {
            guard case .hubUsage(_, _, let totals, let failovers) = try await send(.getHubUsage(period: period)) else {
                throw HerderError.Local(detail: "the hub did not add its logins' usage up")
            }
            answer = .loaded(Answer(totals: totals, failovers: failovers))
        } catch {
            answer = .failed(describe(error))
        }
    }
}

/// The hub's Usage tab: one row per login, what it used over the period on every machine next
/// to what is left of its limits; a row opens to its machines, models and days.
struct HubUsageSection: View {
    @Bindable var usage: HubUsage
    let logins: HubLogins
    /// The hub's name.
    var hub = ""
    let hostNames: [HostId: String]
    /// The logins opened to their machines, models and days, by pin.
    @State private var open: Set<String>

    init(usage: HubUsage, logins: HubLogins, hub: String = "", hostNames: [HostId: String], open: Set<String> = []) {
        _usage = Bindable(usage)
        self.logins = logins
        self.hub = hub
        self.hostNames = hostNames
        _open = State(initialValue: open)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            SectionHeader(title: "Usage by login") {
                ValueMenu(title: "Period", selection: $usage.period, label: Self.name(usage.period)) {
                    ForEach(HubUsage.periods, id: \.self) { Text(Self.name($0)).tag($0) }
                }
                .accessibilityIdentifier("hub-usage-period")
            }
            switch (usage.answer, logins.list) {
            case (.failed(let why), _), (_, .failed(let why)):
                Callout(.danger, title: "Couldn’t add up the hub’s usage", message: why)
                    .accessibilityIdentifier("hub-usage-error")
            case (.loaded(let answer), .loaded(let list)):
                let report = HubUsageReport(totals: answer.totals, failovers: answer.failovers, logins: list,
                                            hostNames: hostNames)
                if report.logins.isEmpty {
                    EmptyState(symbol: "chart.bar", title: "No logins yet",
                               message: "Add one on the Logins tab, and what sessions on every machine use on it adds up here.")
                        .surface()
                } else {
                    // Where the rows do not fit, as on an iPhone, they show the cost alone.
                    ViewThatFits(in: .horizontal) {
                        rows(report, compact: false)
                        rows(report, compact: true)
                    }
                    Text("Cost is what the tokens would cost at the provider’s API prices; ≈ marks an estimate.")
                        .font(Theme.meta).foregroundStyle(Theme.tertiary)
                }
            default:
                ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.p24)
            }
        }
        .task(id: usage.period) { await usage.reload() }
    }

    private func rows(_ report: HubUsageReport, compact: Bool) -> some View {
        SettingsGroup {
            columnTitles(compact: compact)
            ForEach(report.logins) { login in
                RowDivider()
                HubUsageRow(login: login, open: open.contains(login.pin), compact: compact) {
                    withAnimation(Motion.standard) {
                        if open.contains(login.pin) { open.remove(login.pin) } else { open.insert(login.pin) }
                    }
                }
            }
        }
    }

    /// The amounts' column titles, over the rows.
    private func columnTitles(compact: Bool) -> some View {
        HStack(spacing: Space.p12) {
            Text("Login")
            Spacer(minLength: Space.p8)
            if !compact { Text("Tokens").frame(width: HubUsageRow.tokensWidth, alignment: .trailing) }
            Text("Cost").frame(width: HubUsageRow.costWidth, alignment: .trailing)
            Color.clear.frame(width: HubUsageRow.chevronWidth)
        }
        .font(Theme.caption)
        .foregroundStyle(Theme.tertiary)
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
    }

    /// "Last 7 days".
    static func name(_ period: UsagePeriod) -> String {
        switch period {
        case .day: "Last 24 hours"
        case .week: "Last 7 days"
        case .thirtyDays: "Last 30 days"
        case .month: "This month"
        }
    }
}

/// A login: its name and provider, what it used, what is left of its limits; opened, what it
/// used on each machine, with each model and on each day.
private struct HubUsageRow: View {
    let login: HubUsageReport.Login
    let open: Bool
    /// Shows the cost alone, without the tokens.
    let compact: Bool
    let toggle: () -> Void
    static let tokensWidth: CGFloat = 60
    static let costWidth: CGFloat = 68
    static let chevronWidth: CGFloat = 12

    var body: some View {
        let windows: (session: WindowLeft?, weekly: WindowLeft?) =
            login.login.map { HubLogins.windows($0) } ?? (session: nil, weekly: nil)
        VStack(alignment: .leading, spacing: Space.p12) {
            Button(action: toggle) {
                VStack(alignment: .leading, spacing: Space.p6) {
                    // One anatomy for every row of the list: the list, not the row, picks it. On
                    // an iPhone the name has the row's width, so an email breaks only at its
                    // "@", and the cost goes under the column's title, beside the limits.
                    HStack(alignment: compact ? .top : .center, spacing: Space.p12) {
                        ProviderMark(provider: login.provider, size: 16).frame(width: 20)
                        title
                        Spacer(minLength: Space.p8)
                        if !compact { amount(login.amount) }
                        chevron
                    }
                    if compact {
                        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                            VStack(alignment: .leading, spacing: Space.p4) {
                                limits(windows)
                                note
                            }
                            .font(Theme.meta)
                            Spacer(minLength: 0)
                            amount(login.amount)
                        }
                        .padding(.leading, 32)
                        .padding(.trailing, Self.chevronWidth + Space.p12)
                    } else {
                        HStack(spacing: Space.p16) {
                            limits(windows)
                            note
                            Spacer(minLength: 0)
                        }
                        .font(Theme.meta)
                        .padding(.leading, 32)
                    }
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("hub-usage-\(login.pin)")
            if open { parts }
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p12)
    }

    private var chevron: some View {
        Image(systemName: "chevron.right")
            .font(.caption2.weight(.semibold)).foregroundStyle(Theme.tertiary)
            .rotationEffect(.degrees(open ? 90 : 0))
            .frame(width: Self.chevronWidth)
    }

    private var title: some View {
        // A long name wraps between its parts, never cut: "ad…com" names no one.
        Text(login.login == nil ? "Removed login" : login.title.unbroken)
            .font(Theme.label).foregroundStyle(login.login == nil ? Theme.secondary : Theme.text)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func amount(_ amount: UsageAmount) -> some View {
        HStack(spacing: Space.p12) {
            if !compact {
                Text(amount.turns == 0 ? "—" : UsageReport.tokens(amount.tokens)).foregroundStyle(Theme.secondary)
                    .frame(width: Self.tokensWidth, alignment: .trailing)
            }
            Text(amount.turns == 0 ? "—" : UsageReport.dollars(amount)).foregroundStyle(Theme.text)
                .frame(width: Self.costWidth, alignment: .trailing)
        }
        .font(Theme.body.monospacedDigit())
    }

    @ViewBuilder private func limits(_ windows: (session: WindowLeft?, weekly: WindowLeft?)) -> some View {
        if let session = windows.session { limit("5-hour", session) }
        if let weekly = windows.weekly { limit("Weekly", weekly) }
        if windows.session == nil && windows.weekly == nil {
            Text(login.login == nil ? "No longer on the hub" : "No limits reported").foregroundStyle(Theme.tertiary)
        }
    }

    @ViewBuilder private var note: some View {
        if let limits = HubUsageReport.limits(login) {
            Text(limits).foregroundStyle(Theme.tertiary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func limit(_ name: String, _ window: WindowLeft) -> some View {
        HStack(spacing: Space.p6) {
            Text(name).foregroundStyle(Theme.secondary)
            HeadroomMeter(window: window).frame(width: ProvidersColumns.bar)
            Text("\(Int(window.percentLeft.rounded()))% left").monospacedDigit().foregroundStyle(Theme.text)
            if !window.resets.isEmpty {
                Text("· resets in \(window.resets)").foregroundStyle(Theme.tertiary)
            }
        }
        .lineLimit(1)
        .fixedSize()
        .accessibilityElement(children: .combine)
    }

    /// Machines, models and days side by side where they fit, else one under another.
    private var parts: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: Space.p24) {
                list("Machines", login.machines)
                list("Models", login.models)
                list("Days", login.days)
            }
            VStack(alignment: .leading, spacing: Space.p12) {
                list("Machines", login.machines)
                list("Models", login.models)
                list("Days", login.days)
            }
        }
        .padding(.leading, 32)
        .padding(.bottom, Space.p4)
    }

    private func list(_ title: String, _ parts: [HubUsageReport.Part]) -> some View {
        VStack(alignment: .leading, spacing: Space.p6) {
            Text(title).font(Theme.caption).foregroundStyle(Theme.tertiary)
            if parts.isEmpty {
                Text("None in this period").font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
            ForEach(parts) { part in
                HStack(spacing: Space.p12) {
                    Text(part.name).foregroundStyle(Theme.text).lineLimit(1).truncationMode(.middle)
                        .frame(minWidth: 120, maxWidth: 220, alignment: .leading)
                    Text(UsageReport.tokens(part.amount.tokens)).foregroundStyle(Theme.secondary)
                        .frame(width: Self.tokensWidth, alignment: .trailing)
                    Text(UsageReport.dollars(part.amount)).foregroundStyle(Theme.text)
                        .frame(width: Self.costWidth, alignment: .trailing)
                }
                .font(Theme.meta.monospacedDigit())
            }
        }
        .frame(maxWidth: 360, alignment: .leading)
    }
}
