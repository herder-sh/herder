import Foundation
import Herder
import LocalAuthentication
import Observation

/// Something that asks you to sign with your passkey: a new machine that wants you as its owner
/// (`herder install`'s `herder://own` link), a terminal signing in as you (`herder login`'s
/// `herder://login` link), or a browser signing in to a hub's web hostname (its page's
/// `herder://browser` link, or its code typed). Its code must match the one the terminal or
/// browser shows, so nobody else's request is approved in its place.
struct ApprovalRequest: Equatable, Hashable {
    enum Kind: Equatable, Hashable {
        case machine
        case login
        case browser
    }

    /// A browser's request as the hub waiting with it describes it.
    struct Browser: Equatable, Hashable {
        /// The hub the browser signs in to.
        let hostId: HostId
        /// "Safari on macOS", from its user agent.
        let client: String
        /// When the request ends, as the hub gave it; approving confirms it.
        let expiresAt: String
        /// When the browser asked; nil from a hub too old to tell.
        var startedAt: String?
    }

    /// A terminal's waiting login, as its machine tells of it.
    enum Login: Equatable, Hashable {
        /// What the device calls itself, where it connects from, and since when it waits; the
        /// device's certificate fingerprint, which approving names, and the socket its
        /// connection came in on, when the machine tells them.
        case known(client: String, address: String?, route: LoginRoute, startedAt: String,
                   device: String? = nil, peer: String? = nil)
        /// The machine's herder is from before it tells.
        case untold

        /// Reads a machine's answer to `inspectLogin`. Any failure but a machine too old to
        /// know the command is thrown: then there is nothing to approve.
        @MainActor static func read(_ inspect: () async throws -> CommandResult) async throws -> Login {
            do {
                guard case .waitingLogin(let client, let address, let route, let startedAt, let device, let peer) = try await inspect()
                else { throw HerderError.Local(detail: "The machine answered something else.") }
                return .known(client: client, address: address, route: route, startedAt: startedAt,
                              device: device, peer: peer)
            } catch let error as HerderError where error.needsNewerHerder {
                return .untold
            } catch HerderError.Rejected(let info) where info.code == .notFound {
                throw HerderError.Local(detail: nothingWaits)
            }
        }

        /// Why looking a code up found nothing: no login waits with it on that machine.
        static let nothingWaits = "Nothing waits to sign in with that code there. Check the code, or start the login again."

        /// The device approving names, so no other is approved in its place.
        var device: String? {
            guard case .known(_, _, _, _, let device, _) = self else { return nil }
            return device
        }
    }

    /// A login that came through the bridge of herder on this computer: the stream the daemon
    /// here carries to the machine, for the page the browser runs (docs/specs/web-local-bridge.md).
    struct ThisComputer: Equatable, Hashable {
        /// What the page says it is: the `Origin` the bridge let in.
        let origin: String

        /// Whether `login`, to the machine of `fingerprint`, came through this computer's
        /// bridge: the machine's word for the socket it came in on (`peer`), and that of the
        /// daemon on this computer, `gateway`, asked through `inspect`, that a stream it carries
        /// to that machine has that socket now. Nil whenever either can't tell: with no daemon
        /// here answering, from a machine that doesn't tell the socket, or a daemon that
        /// doesn't know the question. Only then is the sheet the ordinary one.
        @MainActor static func check(_ login: Login?, fingerprint: String, gateway: GatewayState,
                                     inspect: (HostId, CommandBody) async throws -> CommandResult) async -> ThisComputer? {
            guard case .known(_, _, _, _, _, let peer?)? = login, case .through(let own) = gateway,
                  case .bridgeStream(let origin, _)? = try? await inspect(own, .inspectBridge(target: fingerprint.lowercased(), peer: peer))
            else { return nil }
            return ThisComputer(origin: origin)
        }
    }

    let kind: Kind
    /// The new machine's name, as its link says it, or else its address; for a login, the
    /// machine's address; for a browser, the web hostname it signs in to.
    let name: String
    /// The code the terminal shows: "K7Q4PD".
    let code: String
    /// The machine's TLS fingerprint, hex.
    let fingerprint: String
    /// Where the machine listens: "10.0.4.17:7447".
    let hosts: [String]
    /// A browser's request, once a hub of yours answered for its code.
    var browser: Browser?
    /// A terminal's login, once its machine answered for its code.
    var login: Login?
    /// The bridge of herder on this computer that carried the login, once its daemon said so.
    var thisComputer: ThisComputer?

    /// A `herder://own` link of `herder service install`, or a `herder://login` link of
    /// `herder login`; nil for another link, or one missing what it needs.
    init?(url: URL) {
        let link = url.absoluteString
        switch url.host()?.lowercased() {
        case "own":
            guard let uri = try? parseOwnUri(link: link) else { return nil }
            self.init(kind: .machine, name: uri.name ?? Self.address(uri.hosts.first ?? ""), code: uri.code,
                      fingerprint: uri.fingerprint, hosts: uri.hosts)
        case "login":
            guard let uri = try? parseLoginUri(link: link) else { return nil }
            self.init(kind: .login, name: Self.address(uri.hosts.first ?? ""), code: uri.code,
                      fingerprint: uri.fingerprint, hosts: uri.hosts)
        case "browser":
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            guard let host = items.first(where: { $0.name == "host" })?.value, !host.isEmpty,
                  let code = items.first(where: { $0.name == "code" })?.value, !code.isEmpty
            else { return nil }
            self.init(kind: .browser, name: host, code: code, fingerprint: "", hosts: [])
        default:
            return nil
        }
    }

    init(kind: Kind, name: String, code: String, fingerprint: String, hosts: [String], browser: Browser? = nil,
         login: Login? = nil) {
        self.kind = kind
        self.name = name
        self.code = code
        self.fingerprint = fingerprint
        self.hosts = hosts
        self.browser = browser
        self.login = login
    }

    /// One fact an approval shows, by its name.
    struct Fact: Equatable {
        let name: String
        let value: String
    }

    /// Which device asks, from where and since when; for a machine, where it is.
    func facts(now: Date) -> [Fact] {
        switch kind {
        case .machine:
            return about.isEmpty ? [] : [Fact(name: "Address", value: about)]
        case .login:
            guard case .known(let client, let address, let route, let startedAt, _, _)? = login else { return [] }
            let calls = Fact(name: "Calls itself", value: client.isEmpty ? "No name given" : client)
            if let thisComputer {
                // Its address is this computer's own: what counts is the page it says it is.
                return [Fact(name: "From", value: "A page that says it is \(thisComputer.origin)"), calls,
                        Fact(name: "Started", value: Self.started(startedAt, now: now))]
            }
            return [calls,
                    Fact(name: "Address", value: Self.origin(address, route)),
                    Fact(name: "Started", value: Self.started(startedAt, now: now))]
        case .browser:
            guard let browser else { return [] }
            return [Fact(name: "Browser", value: browser.client)]
                + (browser.startedAt.map { [Fact(name: "Started", value: Self.started($0, now: now))] } ?? [])
        }
    }

    /// Said instead of the facts a herder too old to tell them leaves out.
    var untold: String? {
        switch kind {
        case .machine: nil
        case .login:
            login == .untold
                ? "The herder on \(name) is too old to tell which device asks. Update it there to see that here." : nil
        case .browser:
            browser != nil && browser?.startedAt == nil
                ? "The hub at \(name) is too old to tell when the browser asked. Update it to see that here." : nil
        }
    }

    /// The address and whose word it is, or why none is known.
    private static func origin(_ address: String?, _ route: LoginRoute) -> String {
        guard let address else {
            return switch route {
            case .hub: "Not known: it comes through your hub"
            case .tunnel: "Not known: it comes through a tunnel"
            case .direct, .unknown: "Not known"
            }
        }
        return "\(address), " + (route == .tunnel ? "as the tunnel reports it" : "or a router or proxy on the way")
    }

    /// "14:02 (3m ago)".
    private static func started(_ at: String, now: Date) -> String {
        guard let date = Timestamp.date(at) else { return at }
        let age = Timestamp.age(date, now: now)
        return "\(date.formatted(date: .omitted, time: .shortened)) (\(age == "now" ? "just now" : "\(age) ago"))"
    }

    /// "10.0.4.17": where the machine is, under its name.
    var about: String { hosts.first.map(Self.address) ?? "" }

    /// "K7Q · 4PD": the code in two halves, as the terminal prints it.
    var spokenCode: String { Self.halves(code) }

    nonisolated static func halves(_ code: String) -> String {
        let code = code.uppercased().filter { $0.isLetter || $0.isNumber }
        let middle = code.index(code.startIndex, offsetBy: (code.count + 1) / 2)
        return code.count < 4 ? code : "\(code[..<middle]) · \(code[middle...])"
    }

    /// "ab12 9f3c … e07d": enough of the fingerprint to compare at a glance.
    var shortFingerprint: String { Self.short(fingerprint) }

    nonisolated static func short(_ fingerprint: String) -> String {
        let hex = fingerprint.lowercased().filter(\.isHexDigit)
        guard hex.count > 12 else { return hex }
        return "\(hex.prefix(4)) \(hex.dropFirst(4).prefix(4)) … \(hex.suffix(4))"
    }

    /// "10.0.4.17" of "10.0.4.17:7447", and "fe80::1" of "[fe80::1]:7447".
    nonisolated static func address(_ host: String) -> String {
        if host.hasPrefix("["), let end = host.firstIndex(of: "]") {
            return String(host[host.index(after: host.startIndex)..<end])
        }
        return host.split(separator: ":").count == 2 ? String(host.split(separator: ":")[0]) : host
    }
}

/// Approving a request: Face ID signs what the machine asks, and the machine takes you as its
/// owner or signs the terminal in. "Not mine" declines it, and closing the Face ID prompt leaves
/// it to be asked again.
@MainActor @Observable
final class Approval {
    enum State: Equatable {
        case asking
        case signing
        case approved
        case declined
        case failed(String)
    }

    /// Approves with the passkey you have, or with one made now under the name given: the
    /// machine to open after, for a new one.
    typealias Run = @MainActor (Authenticator, _ newPasskey: String?) async throws -> HostId?

    let request: ApprovalRequest
    private(set) var state = State.asking
    /// The new machine, once it is yours.
    private(set) var machine: HostId?
    private let authenticator: Authenticator
    private let run: Run

    init(_ request: ApprovalRequest, authenticator: Authenticator, run: @escaping Run) {
        self.request = request
        self.authenticator = authenticator
        self.run = run
    }

    /// Approves with the passkey you have; with `newPasskey`, a name, with one made now instead.
    func approve(newPasskey: String? = nil) async {
        state = .signing
        do {
            machine = try await run(authenticator, newPasskey)
            state = .approved
        } catch {
            state = isCancelled(error) ? .asking : .failed(describe(error))
        }
    }

    func decline() {
        state = .declined
    }
}

/// What unlocks the passkey on this device, as buttons name it: "Face ID", "Touch ID".
enum Biometry {
    @MainActor static let name: String = {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        switch context.biometryType {
        case .faceID: return "Face ID"
        case .touchID: return "Touch ID"
        case .opticID: return "Optic ID"
        default:
            #if os(iOS)
            return "Face ID"
            #else
            return "Touch ID"
            #endif
        }
    }()
}

extension Fleet {
    /// The machine of a TLS fingerprint, once paired.
    func machine(fingerprint: String) -> Machine? {
        machines.first { $0.fingerprint.lowercased() == fingerprint.lowercased() }
    }

    /// Approves `request` with your passkey: a new machine takes you as its owner and is saved,
    /// its host id returned; a terminal is signed in as you. With `newPasskey`, a name, a machine
    /// takes a new person of that name, with a passkey made now.
    func approve(_ request: ApprovalRequest, with authenticator: Authenticator,
                 newPasskey: String? = nil) async throws -> HostId? {
        switch request.kind {
        case .machine:
            let pending = try await client.signIn(hosts: await reachable(request), fingerprint: request.fingerprint, passkeys: [])
            let hostId = try await claim(request, pending, authenticator: authenticator, newPasskey: newPasskey)
            settleClaim(request, .success(hostId))
            return hostId
        case .login:
            guard request.login != nil else {
                throw HerderError.Local(detail: "look the login up by its code first")
            }
            let hostId = try loginMachine(request)
            guard case .passkeyChallenge(let challenge, _) = try await client.send(hostId: hostId, command: .passkeyChallenge)
            else { throw HerderError.Local(detail: "\(request.name) did not send a challenge") }
            let assertion = try await authenticator.sign(challenge)
            _ = try await client.send(hostId: hostId, command: .approveLogin(code: request.code, assertion: assertion,
                                                                              device: request.login?.device))
            return nil
        case .browser:
            guard let browser = request.browser else {
                throw HerderError.Local(detail: "look the browser up by its code first")
            }
            guard case .passkeyChallenge(let challenge, _) = try await client.send(hostId: browser.hostId, command: .passkeyChallenge)
            else { throw HerderError.Local(detail: "\(request.name) did not send a challenge") }
            let assertion = try await authenticator.sign(challenge)
            _ = try await client.send(hostId: browser.hostId, command: .approveBrowserLogin(
                code: request.code, hostname: request.name, expiresAt: browser.expiresAt, assertion: assertion))
            return nil
        }
    }

    /// `request`, a terminal's login, with what its machine tells of it: which device waits,
    /// from where and since when. Thrown when nothing waits with its code.
    func lookedUp(_ request: ApprovalRequest) async throws -> ApprovalRequest {
        let hostId = try loginMachine(request)
        var request = request
        request.login = try await ApprovalRequest.Login.read {
            try await client.send(hostId: hostId, command: .inspectLogin(code: request.code))
        }
        request.thisComputer = await ApprovalRequest.ThisComputer.check(
            request.login, fingerprint: request.fingerprint, gateway: client.gateway()
        ) { own, question in
            try await client.send(hostId: own, command: question)
        }
        return request
    }

    /// The machine a terminal signs in to, which this device is on.
    private func loginMachine(_ request: ApprovalRequest) throws -> HostId {
        guard let hostId = machine(fingerprint: request.fingerprint)?.hostId else {
            throw HerderError.Local(detail: "this device is not paired with \(request.name)")
        }
        return hostId
    }

    /// The browser waiting to sign in with `code` on one of your hubs, as it describes it: on
    /// `hostname` when its link names one. Machines that serve no web hostname, or know no
    /// such code, are passed over.
    func browserRequest(code: String, hostname: String? = nil) async throws -> ApprovalRequest {
        let hubs = machines.filter { $0.connection == .connected }.map(\.hostId)
        return try await Self.browserRequest(code: code, hostname: hostname, on: hubs) { hub in
            try await client.send(hostId: hub, command: .inspectBrowserLogin(code: code))
        }
    }

    /// The same, by what `inspect` hears from each of `hubs` in turn.
    static func browserRequest(code: String, hostname: String?, on hubs: [HostId],
                               inspect: (HostId) async throws -> CommandResult) async throws -> ApprovalRequest {
        var lockedOut: HerderError?
        for hub in hubs {
            let answer: CommandResult?
            do {
                answer = try await inspect(hub)
            } catch HerderError.Rejected(let info) where info.code == .conflict {
                // Too many wrong codes: the hub says to wait, but another may know this one.
                lockedOut = lockedOut ?? HerderError.Rejected(info: info)
                continue
            } catch {
                answer = nil
            }
            guard case .browserLoginRequest(let host, let browser, let startedAt, let expiresAt)? = answer,
                  hostname == nil || hostname == host
            else { continue }
            return ApprovalRequest(kind: .browser, name: host, code: code, fingerprint: "", hosts: [],
                                   browser: .init(hostId: hub, client: browser, expiresAt: expiresAt,
                                                  startedAt: startedAt))
        }
        throw lockedOut ?? HerderError.Local(detail: "No hub of yours has a browser waiting with \(ApprovalRequest.halves(code)). Check the code, or start again in the browser.")
    }

    /// Signs this device in to the machine at `hosts` with `authenticator`'s passkey, as the
    /// person the machine knows by it, and saves the machine; its host id returned. With
    /// `passkeys`, credential ids as a fleet link names them, only one of those may sign.
    func signIn(hosts: [String], fingerprint: String, passkeys: [String] = [],
                with authenticator: Authenticator) async throws -> HostId {
        let pending = try await client.signIn(hosts: hosts, fingerprint: fingerprint, passkeys: passkeys)
        let assertion = try await authenticator.sign(pending.challenge())
        return try await pending.finish(signIn: .passkey(assertion: assertion)).hostId
    }

    /// Takes the machine of `pending` as yours: with the passkey your machines know you by; on a
    /// device with none of your machines yet, with the passkey you have, as the person the
    /// machine already knows by it, never as a new one; with `newPasskey`, a name, as a new
    /// person with a passkey made now.
    private func claim(_ request: ApprovalRequest, _ pending: PendingSignIn, authenticator: Authenticator,
                       newPasskey: String?) async throws -> HostId {
        if let name = newPasskey {
            guard let creation = pending.registration(),
                  let userId = Data(base64URL: creation.userHandle), let challenge = Data(base64URL: creation.challenge)
            else { throw HerderError.Local(detail: "the machine did not offer to make a passkey") }
            let registration = try await authenticator.register(name: name, userId: userId, challenge: challenge)
            let person = NewPerson(name: name, passkey: .register(registration: registration))
            return try await pending.finish(signIn: .claimOwnership(code: request.code, person: person, devices: [])).hostId
        }
        let people = FleetPeople(fleet: self)
        await people.reload(machines)
        let known = Self.yours(FleetPeople.me(machines), in: people.people)
        let assertion = try await authenticator.sign(pending.challenge())
        if !known.isEmpty {
            guard let person = known.first(where: { $0.passkeys.contains { $0.credentialId == assertion.id } }),
                  let key = person.passkeys.first(where: { $0.credentialId == assertion.id })
            else { throw HerderError.Local(detail: "that passkey is not the one your machines know") }
            let owner = NewPerson(name: person.name,
                                  passkey: .existing(personId: person.personId, key: key, assertion: assertion))
            return try await pending.finish(signIn: .claimOwnership(code: request.code, person: owner, devices: [])).hostId
        }
        do {
            return try await pending.finish(signIn: .passkey(assertion: assertion)).hostId
        } catch HerderError.SignInRefused(let refusal, _) {
            switch refusal {
            case .otherPasskey(let passkeys):
                throw HerderError.Local(detail: "\(request.name) knows you by another passkey: \(FleetJoin.passkeyPlaces(passkeys)). Approve with that one.")
            case .unknownPerson:
                throw HerderError.Local(detail: "\(request.name) does not know you yet. Approve a machine that knows you first, then this one.")
            case .userNotVerified:
                throw HerderError.Local(detail: "\(Biometry.name) was skipped. Approve again, and confirm with \(Biometry.name).")
            }
        }
    }

    /// The device's user's full name, to suggest for a new passkey; empty on iOS, whose user is
    /// always "Mobile User".
    nonisolated static var deviceUserName: String {
        #if os(macOS)
        NSFullUserName()
        #else
        ""
        #endif
    }

    /// You as a machine lists you with your passkeys, when one does.
    nonisolated static func keyed(_ me: PersonId?, in people: [HostId: [PersonInfo]]) -> PersonInfo? {
        people.values.joined().first { $0.personId == me && !$0.passkeys.isEmpty }
    }
}
