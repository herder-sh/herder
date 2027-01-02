import Foundation
import Herder
import Observation
import SwiftUI

/// The provider logins in a hub's CLIProxyAPI, for its owners: listed without their tokens,
/// added through the provider's sign-in, and removed. Each change goes to the hub, which drives
/// the proxy on its own machine.
@MainActor @Observable
final class HubLogins {
    typealias Send = @MainActor (CommandBody) async throws -> CommandResult

    let hub: HostId
    private let send: Send
    /// Told of each list the hub answers with, and nil when it did not list them.
    private let listed: @MainActor ([ProviderLogin]?) -> Void
    private(set) var list: Load<[ProviderLogin]> = .asking {
        didSet {
            switch list {
            case .asking: break
            case .loaded(let logins): listed(logins)
            case .failed: listed(nil)
            }
        }
    }

    init(hub: HostId, listed: @escaping @MainActor ([ProviderLogin]?) -> Void = { _ in }, send: @escaping Send) {
        self.hub = hub
        self.listed = listed
        self.send = send
    }

    /// The logins of `hub`, sent through `fleet`, which keeps the latest list for Providers and
    /// the account pages (`Fleet.providerLogins`).
    convenience init(fleet: Fleet, hub: HostId) {
        let client = fleet.client
        self.init(hub: hub, listed: { fleet.keep($0, of: hub) }) {
            try await client.send(hostId: hub, command: $0)
        }
    }

    var logins: [ProviderLogin] {
        if case .loaded(let logins) = list { logins } else { [] }
    }

    /// Asks the hub for its proxy's logins.
    func reload() async {
        do {
            guard case .providerLogins(let logins) = try await send(.listProviderLogins) else {
                throw HerderError.Local(detail: "the hub did not list its provider logins")
            }
            list = .loaded(logins)
        } catch {
            list = .failed(describe(error))
        }
    }

    /// Has the proxy start signing in to `provider`: the login and the URL to sign in at. With
    /// `again`, it signs that login in again, replacing its tokens in place: it keeps its name,
    /// pin, label and fallback mark, so it stays the same account on every host.
    func start(_ provider: Provider, again: String? = nil) async throws -> (loginId: String, url: String) {
        guard case .providerLoginStarted(let loginId, let url) = try await send(.startProviderLogin(provider: provider, name: again)) else {
            throw HerderError.Local(detail: "the hub did not start the login")
        }
        return (loginId, url)
    }

    /// Hands the proxy the address the browser was sent to; the list once it holds the login.
    func complete(_ loginId: String, redirectUrl: String) async throws {
        let address = redirectUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard case .providerLogins(let logins) = try await send(.completeProviderLogin(loginId: loginId, redirectUrl: address)) else {
            throw HerderError.Local(detail: "the hub did not finish the login")
        }
        list = .loaded(logins)
    }

    /// Stops a login that is waiting; one that is no longer waiting needs nothing.
    func cancel(_ loginId: String) async {
        _ = try? await send(.cancelProviderLogin(loginId: loginId))
    }

    /// Why the hub refused the last change to each login, by its name; cleared by the next.
    private(set) var errors: [String: String] = [:]
    /// The logins with a change on its way.
    private(set) var changing: Set<String> = []

    /// Names `login` for every host it is an account on; an empty name goes back to its email.
    /// Whether the hub took it.
    @discardableResult
    func rename(_ login: ProviderLogin, to label: String) async -> Bool {
        let label = label.trimmingCharacters(in: .whitespacesAndNewlines)
        guard label != Self.ownName(login) else { return true }
        return await change(login, label: label, fallback: nil)
    }

    /// Marks `login` fallback-only, or primary again, on every host.
    func setFallback(_ login: ProviderLogin, _ fallback: Bool) async {
        guard fallback != login.fallback else { return }
        await change(login, label: nil, fallback: fallback)
    }

    @discardableResult
    private func change(_ login: ProviderLogin, label: String?, fallback: Bool?) async -> Bool {
        errors[login.name] = nil
        changing.insert(login.name)
        defer { changing.remove(login.name) }
        do {
            guard case .providerLogins(let logins) = try await send(.setProviderLogin(name: login.name, label: label,
                                                                                         fallback: fallback)) else {
                throw HerderError.Local(detail: "the hub did not list its provider logins")
            }
            list = .loaded(logins)
            return true
        } catch {
            errors[login.name] = describe(error)
            return false
        }
    }

    func remove(_ login: ProviderLogin) async throws {
        try await remove(named: login.name)
    }

    /// Has the proxy drop the login `name` and its tokens, on every host at once.
    func remove(named name: String) async throws {
        _ = try await send(.removeProviderLogin(name: name))
        await reload()
    }

    /// What is left of `login`'s session and weekly windows, as it last reported them; nil for
    /// one it never reported.
    nonisolated static func windows(_ login: ProviderLogin, now: Date = .now) -> (session: WindowLeft?, weekly: WindowLeft?) {
        (ProviderAccounts.latest("Session", of: login.usage, now: now),
         ProviderAccounts.latest("Weekly", of: login.usage, now: now))
    }

    /// The name the owner gave `login`; empty while it goes by its email.
    nonisolated static func ownName(_ login: ProviderLogin) -> String {
        login.label == login.email ? "" : login.label ?? ""
    }

    /// The logins whose tokens the provider no longer takes: sessions on them fail until their
    /// owner logs them in again.
    var signedOut: [ProviderLogin] {
        logins.filter { $0.state == .needsSignIn }
    }

    /// The providers the proxy signs in to from an app.
    nonisolated static let providers: [Provider] = ["claude", "codex"]

    /// A login's name, never the proxy's file: the owner's name for it, else its email, else
    /// "Claude login (no email)". A later login of `among` that reads the same, of the same
    /// provider and email, adds its place among them: "Work (2)". The proxy names such a login
    /// with a suffix, so the shorter file name is the earlier one.
    nonisolated static func title(_ login: ProviderLogin, among: [ProviderLogin]) -> String {
        let name = ownTitle(login)
        let namesakes = among
            .filter { $0.provider == login.provider && $0.email == login.email && ownTitle($0) == name }
            .map(\.name)
            .sorted { ($0.count, $0) < ($1.count, $1) }
        guard let place = namesakes.firstIndex(of: login.name), place > 0 else { return name }
        return "\(name) (\(place + 1))"
    }

    /// The name `login` goes by alone.
    private nonisolated static func ownTitle(_ login: ProviderLogin) -> String {
        login.label ?? login.email ?? "\(ModelCatalog.providerName(login.provider)) login (no email)"
    }

    /// A login's second line: its provider, its email when the title is not, and "fallback"
    /// when it is one.
    nonisolated static func subtitle(_ login: ProviderLogin, among: [ProviderLogin]) -> String {
        var parts = [ModelCatalog.providerName(login.provider)]
        if let email = email(login, among: among) { parts.append(email) }
        if login.fallback { parts.append("fallback") }
        return parts.joined(separator: " · ")
    }

    /// Its email, when its title is something else.
    nonisolated static func email(_ login: ProviderLogin, among: [ProviderLogin]) -> String? {
        login.email.flatMap { $0 == title(login, among: among) ? nil : $0 }
    }

    /// Its provider, and "fallback" when it is one: its second line without the email.
    nonisolated static func kind(_ login: ProviderLogin) -> String {
        ([ModelCatalog.providerName(login.provider)] + (login.fallback ? ["fallback"] : [])).joined(separator: " · ")
    }

    /// "Cooling down, back in 59m", "Signed out", ...: whether the proxy can use `login` now.
    nonisolated static func stateLabel(_ login: ProviderLogin, now: Date = .now) -> String {
        switch login.state {
        case .active: return "In use"
        case .coolingDown:
            guard let until = login.until.flatMap(Timestamp.date), until > now else { return "Cooling down" }
            return "Cooling down, back in \(Timestamp.age(now, now: until))"
        case .needsSignIn: return "Signed out"
        case .error: return "Failing"
        case .disabled: return "Turned off"
        }
    }

    /// A state in a word or two, where a row has no room for when it comes back.
    nonisolated static func shortStateLabel(_ state: ProviderLoginState) -> String {
        switch state {
        case .active: "In use"
        case .coolingDown: "Cooling down"
        case .needsSignIn: "Signed out"
        case .error: "Failing"
        case .disabled: "Turned off"
        }
    }

    /// The callout above the list while `signedOut` is not empty: its title and its line.
    nonisolated static func signedOutNotice(_ signedOut: [ProviderLogin], among: [ProviderLogin], hub: String)
        -> (title: String, message: String) {
        guard signedOut.count == 1, let login = signedOut.first else {
            return ("\(signedOut.count) logins are signed out",
                    "Sessions on them fail on every machine on \(hub) until you sign each in again from its ⋯ menu.")
        }
        let account = login.email.map { " as \($0)" } ?? ""
        return ("\(title(login, among: among)) is signed out",
                "Sessions on it fail on every machine on \(hub) until you sign in again\(account).")
    }

    /// The tone of a login's state; nil for one in use, which needs no mark.
    nonisolated static func stateTone(_ state: ProviderLoginState) -> Tone? {
        switch state {
        case .active: nil
        case .coolingDown: .warning
        case .needsSignIn, .error: .danger
        case .disabled: .neutral
        }
    }

}

extension Fleet {
    /// The hubs that tell this device their logins: the connected ones its user owns. A hub
    /// refuses anyone else.
    var loginHubs: [HostId] {
        machines.filter { $0.isHub && $0.role == .owner && $0.connection == .connected }.map(\.hostId)
    }

    /// Takes what `hub` listed. Nil, when it did not, forgets what it said before, as does an
    /// answer that arrives once it went away.
    func keep(_ logins: [ProviderLogin]?, of hub: HostId, now: Date = .now) {
        let logins = loginHubs.contains(hub) ? logins : nil
        // A poll that changes nothing redraws nothing.
        if providerLogins[hub] != logins { providerLogins[hub] = logins }
        providerLoginsListed[hub] = logins.map { _ in now }
    }

    /// Asks each of `loginHubs` for its logins, at once, into `providerLogins`.
    func refreshProviderLogins(now: Date = .now) async {
        await withTaskGroup(of: Void.self) { group in
            for hub in loginHubs { group.addTask { await self.refreshProviderLogins(of: hub, now: now) } }
        }
    }

    /// Asks `hub` for its logins. What it said two polls ago or more, as before the page was last
    /// open, is forgotten first.
    private func refreshProviderLogins(of hub: HostId, now: Date = .now) async {
        let oldest = now.addingTimeInterval(-2 * (providerLoginsPoll / .seconds(1)))
        if providerLoginsListed[hub] ?? .distantPast <= oldest { keep(nil, of: hub) }
        await HubLogins(fleet: self, hub: hub).reload()
    }

    /// Asks each of `loginHubs` now and with each `providerLoginsPoll`, until cancelled: while a
    /// page shows them, which starts this again when those hubs change. A slow hub holds up no
    /// other.
    func pollProviderLogins() async {
        await withTaskGroup(of: Void.self) { group in
            for hub in loginHubs {
                group.addTask {
                    while !Task.isCancelled {
                        await self.refreshProviderLogins(of: hub)
                        try? await Task.sleep(for: self.providerLoginsPoll)
                    }
                }
            }
        }
    }
}

/// Adding a login: pick a provider, sign in at the URL the proxy gives, then paste the address
/// the browser ended on. Or logging one in `again`, as its own provider and account, in place.
/// A login left before it is done is cancelled.
@MainActor @Observable
final class LoginAdder {
    let logins: HubLogins
    /// The login signed in again; nil when adding one.
    let again: ProviderLogin?
    var provider: Provider = "claude"
    private(set) var started: (loginId: String, url: String)?
    var address = ""
    private(set) var error: String?
    private(set) var sending = false
    private(set) var done = false

    init(logins: HubLogins, again: ProviderLogin? = nil) {
        self.logins = logins
        self.again = again
        if let again { provider = again.provider }
    }

    /// Signs `login`, one of the logins of a hub the user owns, in again there; nil when it is
    /// not one the hub listed.
    convenience init?(fleet: Fleet, again login: ProviderAccounts.Login) {
        guard let listed = login.listed, let hub = login.hub, hub.owner else { return nil }
        self.init(logins: HubLogins(fleet: fleet, hub: hub.hostId), again: listed)
    }

    func start() async {
        await run { started = try await logins.start(provider, again: again?.name) }
    }

    /// Whether the proxy now holds the login.
    func complete() async -> Bool {
        guard let started else { return false }
        await run {
            try await logins.complete(started.loginId, redirectUrl: address)
            done = true
        }
        return done
    }

    /// Cancels the login if it started and did not finish.
    func leave() async {
        guard let started, !done else { return }
        self.started = nil
        await logins.cancel(started.loginId)
    }

    private func run(_ action: () async throws -> Void) async {
        error = nil
        sending = true
        defer { sending = false }
        do { try await action() } catch { self.error = describe(error) }
    }
}

/// The hub's provider logins: each one a row with its provider, email and state, tagged as the
/// hub's, so shared by every machine on it; Add login; and for owners a ⋯ menu per login with
/// Rename, Use Only as Fallback, Sign In Again and Delete from the hub.
// screen: hub-logins
struct ProviderLoginsSection: View {
    let logins: HubLogins
    /// The hub's name, which the rows and actions name as their scope.
    var hub = ""
    /// Whether this device's user owns the hub: only they change a login.
    var owner = true
    let add: () -> Void
    /// Logs a login in again, in place.
    var signInAgain: (ProviderLogin) -> Void = { _ in }
    let remove: (ProviderLogin) -> Void
    @State private var renaming: ProviderLogin?
    @State private var label = ""
    @Environment(\.touchLayout) private var touch

    init(logins: HubLogins, hub: String = "", owner: Bool = true, add: @escaping () -> Void,
         signInAgain: @escaping (ProviderLogin) -> Void = { _ in }, remove: @escaping (ProviderLogin) -> Void) {
        self.logins = logins
        self.hub = hub
        self.owner = owner
        self.add = add
        self.signInAgain = signInAgain
        self.remove = remove
    }

    var body: some View {
        // Where the rows' tags fit, each row says it is the hub's; where they do not, as on an
        // iPhone, the header says it once for all of them.
        ViewThatFits(in: .horizontal) {
            content(compact: false)
            content(compact: true)
        }
        .alert("Rename \(renaming.map { HubLogins.title($0, among: logins.logins) } ?? "")", isPresented: Binding(
            get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField(renaming?.email ?? "Name", text: $label)
                .accessibilityIdentifier("provider-login-label")
            Button("Cancel", role: .cancel) { renaming = nil }
            Button("Rename") {
                guard let login = renaming else { return }
                let label = label
                Task { await logins.rename(login, to: label) }
            }
        } message: {
            Text("Every machine on \(Scope.hub(hub).place) shows the new name. Leave it empty to go by the email.")
        }
    }

    private func content(compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            SectionHeader(title: "Logins", count: logins.logins.isEmpty ? nil : logins.logins.count) {
                HStack(spacing: Space.p8) {
                    // Every login here has the hub's scope: said once, over them all.
                    ScopeTag(.hub(hub))
                    if owner && !logins.logins.isEmpty {
                        Button("Add login", systemImage: "plus", action: add)
                            .buttonStyle(.primary)
                            .accessibilityIdentifier("provider-login-add")
                    }
                }
            }
            switch logins.list {
            case .asking:
                ProgressView().frame(maxWidth: .infinity).padding(.vertical, Space.p24)
            case .failed(let why):
                Callout(.danger, title: "Couldn’t list the hub’s logins", message: why)
                    .accessibilityIdentifier("provider-logins-error")
            case .loaded(let list) where list.isEmpty:
                EmptyState(symbol: "person.badge.key", title: "No logins yet",
                           message: "Add a Claude or Codex login, and every machine on \(Scope.hub(hub).place) can run sessions on it.") {
                    if owner {
                        Button("Add login", systemImage: "plus", action: add)
                            .buttonStyle(.primary)
                            .accessibilityIdentifier("provider-login-add")
                    }
                }
                .surface()
            case .loaded(let list):
                if !logins.signedOut.isEmpty { signedOutNotice }
                SettingsGroup {
                    ForEach(Array(list.enumerated()), id: \.element.name) { index, login in
                        if index > 0 { RowDivider() }
                        row(login, among: list, compact: compact)
                    }
                }
                ForEach(list.filter { logins.errors[$0.name] != nil }, id: \.name) { login in
                    Callout(.danger, title: "Couldn’t change \(HubLogins.title(login, among: list))",
                            message: logins.errors[login.name] ?? "")
                        .accessibilityIdentifier("provider-login-error-\(login.name)")
                }
            }
        }
    }

    /// One callout for every login the provider signed out, with its fix when there is one.
    private var signedOutNotice: some View {
        let signedOut = logins.signedOut
        let notice = HubLogins.signedOutNotice(signedOut, among: logins.logins, hub: Scope.hub(hub).place)
        return Callout(tone: .danger, title: notice.title, message: notice.message) {
            if owner, signedOut.count == 1, let login = signedOut.first {
                Button("Sign in again…") { signInAgain(login) }
                    .buttonStyle(.secondary)
                    .accessibilityIdentifier("provider-login-again-\(login.name)")
            }
        }
        .accessibilityIdentifier("provider-logins-signed-out")
    }

    @ViewBuilder private func row(_ login: ProviderLogin, among list: [ProviderLogin], compact: Bool) -> some View {
        Group {
            if touch {
                touchRow(login, among: list)
            } else {
                DataRow(title: HubLogins.title(login, among: list), subtitle: HubLogins.subtitle(login, among: list)) {
                    ProviderMark(provider: login.provider, size: 16).frame(width: 20)
                } accessories: {
                    state(login, short: compact)
                } menu: {
                    menu(login)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("provider-login-\(login.name)")
    }

    /// A login on an iPhone. Its email is the account it is, so, unlike a `DataRow`'s subtitle,
    /// it has a line of its own and is never cut: it and the name break only after their "@".
    /// Under them, its provider with its state at the line's end.
    private func touchRow(_ login: ProviderLogin, among list: [ProviderLogin]) -> some View {
        let title = HubLogins.title(login, among: list)
        return HStack(alignment: .top, spacing: Space.p12) {
            ProviderMark(provider: login.provider, size: 16).frame(width: 20).padding(.top, Space.p2)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(title.unbroken).font(Theme.label).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                if let email = HubLogins.email(login, among: list) {
                    Text(email.unbroken).font(Theme.meta).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Text(HubLogins.kind(login)).font(Theme.meta).foregroundStyle(Theme.secondary)
                    Spacer(minLength: Space.p8)
                    HStack(spacing: Space.p6) { state(login, short: true) }.fixedSize()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            MoreMenu(help: "Actions for \(title)") { menu(login) }.controlSize(.small)
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
        .frame(minHeight: Theme.tallRowHeight)
    }

    /// Its state, when it isn't in use, and a spinner while a change to it is on its way.
    @ViewBuilder private func state(_ login: ProviderLogin, short: Bool) -> some View {
        if let tone = HubLogins.stateTone(login.state) {
            Badge(short ? HubLogins.shortStateLabel(login.state) : HubLogins.stateLabel(login), tone: tone, dot: true)
                .help(login.message ?? "")
        }
        if logins.changing.contains(login.name) { ProgressView().controlSize(.small) }
    }

    @ViewBuilder private func menu(_ login: ProviderLogin) -> some View {
        Button("Rename…", systemImage: "pencil") {
            label = HubLogins.ownName(login)
            renaming = login
        }
        .accessibilityIdentifier("provider-login-rename-\(login.name)")
        Toggle("Use only as fallback", isOn: Binding(get: { login.fallback },
                                                      set: { on in Task { await logins.setFallback(login, on) } }))
            .disabled(logins.changing.contains(login.name))
            .accessibilityIdentifier("provider-login-fallback-\(login.name)")
        Button("Sign in again…", systemImage: "arrow.clockwise") { signInAgain(login) }
        Divider()
        Button("Delete from \(Scope.hub(hub).place)…", systemImage: "trash", role: .destructive) { remove(login) }
            .accessibilityIdentifier("provider-login-remove-\(login.name)")
    }
}

/// The sheet that adds a login to the hub, in two steps: pick a provider and continue, then
/// sign in in the browser and paste the address it ended on. Or signs a login in again.
// screen: add-provider-login
struct AddProviderLoginSheet: View {
    @Bindable var adder: LoginAdder
    /// The hub's name, which every machine on it can then use the login from.
    var hub = ""
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL

    var body: some View {
        SheetScaffold(title: adder.again == nil ? "Add a login" : "Sign in again",
                      subtitle: subtitle, height: adder.started == nil ? 320 : 380,
                      hint: adder.started == nil ? "" : "The sign-in link works for 5 minutes.") {
            if adder.started == nil, adder.again == nil {
                FormField(label: "Provider") {
                    Picker("Provider", selection: $adder.provider) {
                        ForEach(HubLogins.providers, id: \.self) { Text(ModelCatalog.providerName($0)).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    .accessibilityIdentifier("provider-login-provider")
                }
            }
            if let started = adder.started {
                FormField(label: "1. Sign in to \(ModelCatalog.providerName(adder.provider))",
                          help: adder.again.map { "In your browser, as \($0.email ?? "the login’s own account"); another account is refused." }
                              ?? "In your browser, as the account to add.") {
                    HStack(spacing: Space.p8) {
                        Button("Open sign-in page", systemImage: "safari") {
                            if let url = URL(string: started.url) { openURL(url) }
                        }
                        .buttonStyle(.secondary)
                        .accessibilityIdentifier("provider-login-open")
                        Button("Copy link", systemImage: "doc.on.doc") { Clipboard.string = started.url }
                            .buttonStyle(.ghost)
                    }
                }
                FormField(label: "2. Paste the address",
                          help: "The browser then opens a localhost page that doesn’t load. Copy its whole address from the address bar.",
                          error: adder.error ?? "") {
                    TextInput(placeholder: "http://localhost:…/callback?code=…", text: $adder.address, mono: true)
                        .accessibilityIdentifier("provider-login-address")
                }
            } else if let error = adder.error {
                Callout(.danger, title: "Couldn’t start the sign-in", message: error)
                    .accessibilityIdentifier("provider-login-error")
            }
        } footer: {
            Spacer()
            if adder.started == nil {
                Button { Task { await adder.start() } } label: { label("Continue") }
                    .buttonStyle(.primary)
                    .disabled(adder.sending)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("provider-login-start")
            } else {
                Button { Task { if await adder.complete() { dismiss() } } } label: {
                    label(adder.again == nil ? "Add login" : "Sign in again")
                }
                .buttonStyle(.primary)
                .disabled(adder.sending || adder.address.trimmingCharacters(in: .whitespaces).isEmpty)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("provider-login-complete")
            }
        }
        .onDisappear { Task { await adder.leave() } }
    }

    /// "Every machine on hub home-hub can use it", or the login signed in again and where.
    private var subtitle: String {
        let place = Scope.hub(hub).place
        guard let again = adder.again else { return "Every machine on \(place) can use it" }
        return "\(HubLogins.title(again, among: adder.logins.logins)) on \(place), keeping its name and settings"
    }

    /// A footer button's title, or a spinner while the hub answers.
    @ViewBuilder private func label(_ title: String) -> some View {
        if adder.sending { ProgressView().controlSize(.small).tint(Theme.onAccent) } else { Text(title) }
    }
}
