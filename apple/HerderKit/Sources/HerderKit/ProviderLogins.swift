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
    private(set) var list: Load<[ProviderLogin]> = .asking

    init(hub: HostId, send: @escaping Send) {
        self.hub = hub
        self.send = send
    }

    /// The logins of `hub`, sent through `fleet`.
    convenience init(fleet: Fleet, hub: HostId) {
        let client = fleet.client
        self.init(hub: hub) { try await client.send(hostId: hub, command: $0) }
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

    /// A login's name in a list: the owner's name for it, else its email, else the proxy's file.
    nonisolated static func title(_ login: ProviderLogin) -> String {
        login.label ?? login.email ?? login.name
    }

    /// A login's second line: its provider, its email when the title is not, "fallback" when it
    /// is one, and, only when another login of `among` of the same provider reads the same, the
    /// proxy's file name, the one thing that tells such namesakes apart.
    nonisolated static func subtitle(_ login: ProviderLogin, among: [ProviderLogin]) -> String {
        var parts = [ModelCatalog.providerName(login.provider)]
        if let email = login.email, email != title(login) { parts.append(email) }
        if login.fallback { parts.append("fallback") }
        let namesakes = among.filter {
            $0.name != login.name && $0.provider == login.provider && title($0) == title(login)
                && $0.email == login.email
        }
        if !namesakes.isEmpty { parts.append(login.name) }
        return parts.joined(separator: " · ")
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
    nonisolated static func signedOutNotice(_ signedOut: [ProviderLogin], hub: String)
        -> (title: String, message: String) {
        guard signedOut.count == 1, let login = signedOut.first else {
            return ("\(signedOut.count) logins are signed out",
                    "Sessions on them fail on every machine on \(hub) until you sign each in again from its ⋯ menu.")
        }
        let account = login.email.map { " as \($0)" } ?? ""
        return ("\(title(login)) is signed out",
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

    /// The removal of `login` from the hub named `hub`, which `hosts` use: what is lost, and on
    /// which machines. It cannot be undone: its sign-in goes, and only signing in again brings
    /// the account back. Beside a login of its provider and email, its own name tells it apart.
    func removal(_ login: ProviderLogin, hub: String, hosts: [String]) -> DestructiveAction {
        let provider = ModelCatalog.providerName(login.provider)
        let machines = hosts.isEmpty ? "Every machine on \(Scope.hub(hub).place)" : Directory.list(hosts)
        let identity = login.email ?? Self.title(login)
        let namesake = logins.contains {
            $0.name != login.name && $0.provider == login.provider && $0.email == login.email
        }
        let account = login.email ?? "this account"
        return DestructiveAction(
            verb: "Remove", object: "\(provider) login", identity: identity,
            detail: namesake && Self.title(login) != identity ? Self.title(login) : "",
            scope: .hub(hub),
            consequences: [
                "\(machines) \(hosts.count == 1 ? "stops" : "stop") using it now; sessions on it move to the hub’s other \(provider) logins.",
            ],
            recovery: nil,
            irreversible: "The sign-in is deleted. To use \(account) again, someone has to sign in to \(provider) again.") {
            do {
                try await self.remove(login)
                return nil
            } catch {
                return describe(error)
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
/// hub's, so shared by every machine on it; Add Login; and for owners a ⋯ menu per login with
/// Rename, Use Only as Fallback, Sign In Again and Remove from the hub.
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
        .alert("Rename \(renaming.map(HubLogins.title) ?? "")", isPresented: Binding(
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
                        Button("Add Login", systemImage: "plus", action: add)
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
                        Button("Add Login", systemImage: "plus", action: add)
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
                    Callout(.danger, title: "Couldn’t change \(HubLogins.title(login))",
                            message: logins.errors[login.name] ?? "")
                        .accessibilityIdentifier("provider-login-error-\(login.name)")
                }
            }
        }
    }

    /// One callout for every login the provider signed out, with its fix when there is one.
    private var signedOutNotice: some View {
        let signedOut = logins.signedOut
        let notice = HubLogins.signedOutNotice(signedOut, hub: Scope.hub(hub).place)
        return Callout(tone: .danger, title: notice.title, message: notice.message) {
            if owner, signedOut.count == 1, let login = signedOut.first {
                Button("Sign In Again…") { signInAgain(login) }
                    .buttonStyle(.secondary)
                    .accessibilityIdentifier("provider-login-again-\(login.name)")
            }
        }
        .accessibilityIdentifier("provider-logins-signed-out")
    }

    private func row(_ login: ProviderLogin, among list: [ProviderLogin], compact: Bool) -> some View {
        DataRow(title: HubLogins.title(login), subtitle: HubLogins.subtitle(login, among: list), titleTruncation: .middle) {
            ProviderMark(provider: login.provider, size: 16).frame(width: 20)
        } accessories: {
            if let tone = HubLogins.stateTone(login.state) {
                Badge(compact ? HubLogins.shortStateLabel(login.state) : HubLogins.stateLabel(login), tone: tone, dot: true)
                    .help(login.message ?? "")
            }
            if logins.changing.contains(login.name) { ProgressView().controlSize(.small) }
        } menu: {
            menu(login)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("provider-login-\(login.name)")
    }

    @ViewBuilder private func menu(_ login: ProviderLogin) -> some View {
        Button("Rename…", systemImage: "pencil") {
            label = HubLogins.ownName(login)
            renaming = login
        }
        .accessibilityIdentifier("provider-login-rename-\(login.name)")
        Toggle("Use Only as Fallback", isOn: Binding(get: { login.fallback },
                                                      set: { on in Task { await logins.setFallback(login, on) } }))
            .disabled(logins.changing.contains(login.name))
            .accessibilityIdentifier("provider-login-fallback-\(login.name)")
        Button("Sign In Again…", systemImage: "arrow.clockwise") { signInAgain(login) }
        Divider()
        Button("Remove from \(Scope.hub(hub).place)…", systemImage: "trash", role: .destructive) { remove(login) }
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
        SheetScaffold(title: adder.again == nil ? "Add a Login" : "Sign In Again",
                      subtitle: subtitle, height: adder.started == nil ? 320 : 480,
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
                        Button("Open Sign-in Page", systemImage: "safari") {
                            if let url = URL(string: started.url) { openURL(url) }
                        }
                        .buttonStyle(.secondary)
                        .accessibilityIdentifier("provider-login-open")
                        Button("Copy Link", systemImage: "doc.on.doc") { Clipboard.string = started.url }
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
                    label(adder.again == nil ? "Add Login" : "Sign In Again")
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
        return "\(HubLogins.title(again)) on \(place), keeping its name and settings"
    }

    /// A footer button's title, or a spinner while the hub answers.
    @ViewBuilder private func label(_ title: String) -> some View {
        if adder.sending { ProgressView().controlSize(.small).tint(Theme.onAccent) } else { Text(title) }
    }
}
