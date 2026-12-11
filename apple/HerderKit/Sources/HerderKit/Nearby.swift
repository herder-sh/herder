import CryptoKit
import Foundation
import Herder
import Observation
import os
import SwiftUI

// Approving a new device from one nearby (P28.14): a Mac or iPhone with no machines asks a
// device of yours next to it, which sends it the `herder://fleet` link Add › A device of yours
// shows, so nobody scans or pastes it. The two find each other over a `NearbyTransport` (Multipeer
// Connectivity in the apps, a fake in tests). The device of yours hears a request only while
// herder is in the foreground on it, and pops it up (`NearbyApproval`); the new device asks only
// while Welcome waits for it (`NearbyJoin`).
//
// Both screens show the same six digits, which the person checks match before approving, as
// Bluetooth's numeric comparison. They come from a key agreement over the transport, with the
// new device committing to its nonce before it sees the other's, so a device in the middle
// cannot pick keys that make the two codes match: it would get the two screens different codes,
// all but one time in a million. The link then travels sealed with the agreed key, so only the
// device that showed the code can read it, and only the one that showed it can have sent it.
//
// A Mac that is to run agents (Welcome's Run agents here, P28.19) asks the other way round: it
// says hello as a machine, and once the codes are agreed sends its own daemon's claim (what its
// `herder://own` link names) with the code of the login its app waits with there, sealed the
// same way. Approving claims the daemon and lets that login in, with one Face ID.

/// A device found nearby, as the transport names it.
struct NearbyPeer: Hashable, Sendable {
    /// Unique among the peers of one transport.
    let id: String
    /// The device's name, as it gives it: "Tomas’s MacBook Pro".
    let name: String
}

/// What a transport reports, on the main actor.
enum NearbyEvent: Sendable {
    /// A peer is seen and being connected to: the new device found it, or the device of yours
    /// got its invitation. Its messages follow once it is connected.
    case found(NearbyPeer)
    /// A peer is connected: messages to it go through from now.
    case connected(NearbyPeer)
    case received(Data, from: NearbyPeer)
    /// A peer once connected is gone.
    case lost(NearbyPeer)
    /// The transport cannot run, such as without local network access.
    case failed(String)
}

/// Finding and talking to devices nearby: listening for them, on a device of yours, or
/// searching for them, on a new one. Messages arrive whole and in order.
protocol NearbyTransport: AnyObject, Sendable {
    /// Starts listening or searching; `events` hears every peer and message until `stop()`.
    func start(_ events: @escaping @MainActor @Sendable (NearbyEvent) -> Void)
    func send(_ data: Data, to peer: NearbyPeer)
    /// Stops listening or searching, and disconnects every peer.
    func stop()
}

/// What a Mac that is to run agents asks a device of yours to approve: its daemon's claim, as
/// its `herder://own` link names it, and the code its app waits to sign in there with.
struct NearbyClaim: Codable, Equatable {
    /// The daemon's name, from its link.
    let name: String
    /// The claim code.
    let code: String
    let fingerprint: String
    /// Where the daemon listens, as its link gives it.
    let hosts: [String]
    /// The code of the login the Mac's app waits with on its daemon.
    let login: String

    init(_ request: ApprovalRequest, login: String) {
        name = request.name
        code = request.code
        fingerprint = request.fingerprint
        hosts = request.hosts
        self.login = login
    }

    /// The machine to approve, as a scanned `herder://own` link gives it.
    var request: ApprovalRequest {
        ApprovalRequest(kind: .machine, name: name, code: code, fingerprint: fingerprint, hosts: hosts)
    }

    var text: String { String(data: (try? JSONEncoder().encode(self)) ?? Data(), encoding: .utf8) ?? "" }

    init?(text: String) {
        guard let claim = try? JSONDecoder().decode(Self.self, from: Data(text.utf8)) else { return nil }
        self = claim
    }
}

/// What the two devices say, in order: the new device's hello, the reply, the new device's
/// nonce, then the link or a refusal. A Mac that is to run agents sends its claim after its
/// nonce, and gets no link.
enum NearbyMessage: Codable, Equatable {
    /// From the new device: its name, its public key, and the hash of its nonce; `machine`
    /// when it asks to join as a machine, and sends its claim next.
    case hello(name: String, key: Data, commitment: Data, machine: Bool? = nil)
    /// From the device of yours: its public key and nonce.
    case reply(key: Data, nonce: Data)
    /// From the new device: its nonce, which must hash to its commitment.
    case reveal(nonce: Data)
    /// From a new machine, after its nonce: its `NearbyClaim`, sealed with the agreed key.
    case claim(sealed: Data)
    /// From the device of yours, once approved: the fleet link, sealed with the agreed key.
    case link(sealed: Data)
    /// From the device of yours: the person declined.
    case declined

    var encoded: Data { (try? JSONEncoder().encode(self)) ?? Data() }

    init?(_ data: Data) {
        guard let message = try? JSONDecoder().decode(Self.self, from: data) else { return nil }
        self = message
    }

    /// For the log: which message, without its keys or link.
    var kind: String {
        switch self {
        case .hello: "hello"
        case .reply: "reply"
        case .reveal: "reveal"
        case .claim: "claim"
        case .link: "link"
        case .declined: "declined"
        }
    }
}

/// Runs `action` on the main actor after the seconds given: `Nearby.after` in the apps, a fake
/// clock in tests.
typealias NearbyAfter = @MainActor (TimeInterval, @escaping @MainActor @Sendable () -> Void) -> Void

/// One side's half of a pairing: a key and a nonce made for this one peer, never reused.
struct NearbyHalf {
    let key = Curve25519.KeyAgreement.PrivateKey()
    let nonce: Data = {
        var generator = SystemRandomNumberGenerator()
        return Data((0..<32).map { _ in UInt8.random(in: .min ... .max, using: &generator) })
    }()

    var publicKey: Data { key.publicKey.rawRepresentation }
    var commitment: Data { Nearby.commitment(nonce) }
}

/// What both sides agreed: the code they show and the key the link is sealed with.
struct NearbyAgreement {
    let code: String
    let key: SymmetricKey

    /// The agreement between `mine` and the other side's public key, with the new device's and
    /// the other's key and nonce in that order. Nil for a key that is not one.
    init?(mine: NearbyHalf, theirs: Data, joiner: (key: Data, nonce: Data), approver: (key: Data, nonce: Data)) {
        guard let other = try? Curve25519.KeyAgreement.PublicKey(rawRepresentation: theirs),
              let secret = try? mine.key.sharedSecretFromKeyAgreement(with: other) else { return nil }
        let transcript = Data(SHA256.hash(data: Data("herder nearby".utf8) + joiner.key + approver.key + joiner.nonce + approver.nonce))
        code = Nearby.code(transcript)
        key = secret.hkdfDerivedSymmetricKey(using: SHA256.self, salt: transcript,
                                             sharedInfo: Data("herder nearby link".utf8), outputByteCount: 32)
    }

    func seal(_ text: String) throws -> Data {
        try ChaChaPoly.seal(Data(text.utf8), using: key).combined
    }

    /// The text `sealed` holds; nil when it was not sealed with this key, or was changed.
    func open(_ sealed: Data) -> String? {
        guard let box = try? ChaChaPoly.SealedBox(combined: sealed),
              let data = try? ChaChaPoly.open(box, using: key) else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

enum Nearby {
    /// The Multipeer service both apps advertise and browse for; its Bonjour types are in the
    /// apps' NSBonjourServices.
    static let service = "herder-nearby"

    /// Every step of setting up a device nearby, on both sides, for Console.app: `log stream
    /// --predicate 'subsystem == "sh.herder.Herder" AND category == "nearby"'`. Never a key, a
    /// code or a link.
    static let log = Logger(subsystem: "sh.herder.Herder", category: "nearby")

    static let after: NearbyAfter = { seconds, action in
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(seconds))
            action()
        }
    }

    static func commitment(_ nonce: Data) -> Data {
        Data(SHA256.hash(data: Data("herder nearby commitment".utf8) + nonce))
    }

    /// "042 917": six digits of `transcript`, in two groups, as both screens show them.
    static func code(_ transcript: Data) -> String {
        let number = transcript.prefix(4).reduce(UInt32(0)) { $0 << 8 | UInt32($1) } % 1_000_000
        return String(format: "%03d %03d", number / 1000, number % 1000)
    }
}

/// A request from a new device, on a device of yours: its name and the code both show.
struct NearbyRequest: Equatable {
    let peer: NearbyPeer
    /// The name the new device gives itself.
    let name: String
    let code: String
    /// A Mac's claim, when it joins as a machine rather than as a device of yours.
    var machine: NearbyClaim?
}

/// The device of yours, while herder is in the foreground on it: it listens for a new device
/// nearby, pops up its request with the code both screens show, and once you approve with your
/// passkey sends it the link to your machines, with a fresh sign-in pass. It never approves by
/// itself. Not now tells the new device no and ignores it for ten minutes. A device that goes
/// away, or stops answering, before it finishes pops up a card saying so. Before `start()`,
/// after `stop()` and in the background it hears nothing.
@MainActor @Observable
final class NearbyApproval {
    enum State: Equatable {
        /// Not listening: herder is in the background, or has nothing to share.
        case off
        case listening
        /// The new device of this name is connecting: no request yet.
        case connecting(String)
        /// A new device asks, and waits for you.
        case asking(NearbyRequest)
        /// You approved: Face ID, then the link.
        case approving(NearbyRequest)
        /// The link went to the device of this name.
        case sent(String)
        /// The Mac of this name is a machine of yours now.
        case added(String)
        /// The device of this name went away, or stopped answering, before it finished.
        case dropped(String)
        /// The transport cannot run, such as without local network access.
        case failed(String)
    }

    /// Asks you to approve, with your passkey: throws when you cancel.
    typealias Confirm = @MainActor () async throws -> Void
    /// The fleet link to send, as text.
    typealias Share = @MainActor () async throws -> String
    /// Claims a Mac's daemon with your passkey and lets its app's login in; throws when you
    /// cancel.
    typealias Claim = @MainActor (NearbyClaim) async throws -> Void

    /// How long Not now ignores a device.
    static let ignoreFor: TimeInterval = 10 * 60
    /// How long a device connecting has to ask, before it counts as dropped.
    static let connectFor: TimeInterval = 10

    /// Whether the app listens at all: not for a profile of its own (`HERDER_PROFILE`) nor a UI
    /// test's fake fleet (`HERDER_FAKE_FLEET`), as `RequestNotifications` asks nothing there: the
    /// system's prompt to find devices on the local network would cover what the test clicks.
    nonisolated static func listens(in environment: [String: String] = ProcessInfo.processInfo.environment) -> Bool {
        environment["HERDER_PROFILE"] == nil && environment["HERDER_FAKE_FLEET"] == nil
    }

    private(set) var state = State.off
    /// Why approving the request failed, to try again.
    private(set) var problem: String?
    private let transport: NearbyTransport
    private let confirm: Confirm
    private let share: Share
    private let claim: Claim
    private let now: () -> Date
    private let after: NearbyAfter
    /// Each peer that said hello: its key and commitment, whether it joins as a machine, and
    /// this side's half for it.
    @ObservationIgnored private var hellos: [NearbyPeer: (name: String, key: Data, commitment: Data, machine: Bool, mine: NearbyHalf)] = [:]
    /// A machine whose code is agreed, waiting for its claim: its name and the code.
    @ObservationIgnored private var claiming: (peer: NearbyPeer, name: String, code: String)?
    /// The peer `connecting` is about.
    @ObservationIgnored private var connectingPeer: NearbyPeer?
    /// The agreement with the peer asking.
    @ObservationIgnored private var agreement: NearbyAgreement?
    /// Went to the background while approving: stops once approving ends.
    @ObservationIgnored private var stopsAfterApproving = false
    /// The devices Not now ignores, by peer id and by the name they give, until when. By name too,
    /// as a device that searches again comes back as a new peer.
    @ObservationIgnored private var ignored: [String: Date] = [:]
    /// Counts state changes, so a timeout armed in one state does nothing in a later one.
    @ObservationIgnored private var epoch = 0

    init(transport: NearbyTransport, confirm: @escaping Confirm, share: @escaping Share, claim: @escaping Claim,
         now: @escaping () -> Date = Date.init, after: @escaping NearbyAfter = Nearby.after) {
        self.transport = transport
        self.confirm = confirm
        self.share = share
        self.claim = claim
        self.now = now
        self.after = after
    }

    var request: NearbyRequest? {
        switch state {
        case .asking(let request), .approving(let request): request
        case .off, .listening, .connecting, .sent, .added, .dropped, .failed: nil
        }
    }

    /// Whether its card is up on its own: a request to answer, the link just sent, or a request
    /// that dropped before it finished.
    var popsUp: Bool {
        switch state {
        case .asking, .approving, .sent, .added, .dropped: true
        case .off, .listening, .connecting, .failed: false
        }
    }

    /// Whether herder counts as in the foreground for listening: anything but the background.
    /// Your passkey's Face ID or Touch ID sheet makes the scene inactive, and approving must
    /// not stop listening under it.
    nonisolated static func foreground(_ phase: ScenePhase) -> Bool {
        phase != .background
    }

    /// Listens while herder is in the foreground, and only then. Going to the background while
    /// approving stops once approving ends, so the link either goes or the request stays to
    /// approve, never half sent.
    func foreground(_ active: Bool) {
        stopsAfterApproving = false
        if active {
            start()
        } else if case .approving = state {
            stopsAfterApproving = true
        } else {
            stop()
        }
    }

    func start() {
        guard state == .off else { return }
        move(.listening)
        transport.start { [weak self] in self?.handle($0) }
    }

    func stop() {
        stopsAfterApproving = false
        guard state != .off else { return }
        move(.off)
        problem = nil
        hellos = [:]
        claiming = nil
        connectingPeer = nil
        agreement = nil
        transport.stop()
    }

    /// Starts listening afresh, after the transport failed.
    func retry() {
        stop()
        start()
    }

    private func move(_ next: State) {
        guard next != state else { return }
        epoch += 1
        Nearby.log.info("approval: \(next.kind, privacy: .public) \(next.detail, privacy: .private)")
        state = next
        if case .connecting(let name) = next {
            let armed = epoch
            after(Self.connectFor) { [weak self] in
                guard let self, self.epoch == armed else { return }
                Nearby.log.error("approval: no request \(Self.connectFor, privacy: .public) s after a device connected")
                self.drop(name)
            }
        }
    }

    func handle(_ event: NearbyEvent) {
        // Stopped, it hears nothing, whatever a transport still delivers.
        guard state != .off else { return }
        switch event {
        case .found(let peer), .connected(let peer):
            guard state == .listening, !isIgnored([peer.id, peer.name]) else { return }
            connectingPeer = peer
            move(.connecting(peer.name))
        case .received(let data, let peer):
            guard let message = NearbyMessage(data) else {
                Nearby.log.error("approval: a message that is not one, \(data.count, privacy: .public) bytes")
                return
            }
            received(message, from: peer)
        case .lost(let peer):
            hellos[peer] = nil
            if claiming?.peer == peer { claiming = nil }
            switch state {
            case .connecting(let name) where connectingPeer == peer: drop(name)
            case .asking(let request) where request.peer == peer: drop(request.name)
            case .approving(let request) where request.peer == peer: drop(request.name)
            default: break
            }
        case .failed(let why):
            move(.failed(why))
        }
    }

    /// The device asking went away before it finished: its card says so.
    private func drop(_ name: String) {
        connectingPeer = nil
        claiming = nil
        agreement = nil
        problem = nil
        move(.dropped(name))
    }

    private func isIgnored(_ keys: [String]) -> Bool {
        let now = now()
        ignored = ignored.filter { $0.value > now }
        return keys.contains { ignored[$0] != nil }
    }

    private func received(_ message: NearbyMessage, from peer: NearbyPeer) {
        Nearby.log.info("approval: received \(message.kind, privacy: .public)")
        switch message {
        case .hello(let name, let key, let commitment, let machine):
            // One request at a time; a second one waits until the first is done.
            guard request == nil, hellos[peer] == nil, !isIgnored([peer.id, peer.name, name]) else { return }
            let mine = NearbyHalf()
            hellos[peer] = (name, key, commitment, machine == true, mine)
            if state == .listening {
                connectingPeer = peer
                move(.connecting(name))
            }
            transport.send(NearbyMessage.reply(key: mine.publicKey, nonce: mine.nonce).encoded, to: peer)
        case .reveal(let nonce):
            guard request == nil, claiming == nil, let hello = hellos.removeValue(forKey: peer) else { return }
            // A nonce that is not the one committed to is a device trying to steer the code.
            guard Nearby.commitment(nonce) == hello.commitment,
                  let agreed = NearbyAgreement(mine: hello.mine, theirs: hello.key,
                                               joiner: (hello.key, nonce),
                                               approver: (hello.mine.publicKey, hello.mine.nonce)) else {
                // Refused without a card: no request came of it.
                Nearby.log.error("approval: a nonce that is not the one committed to")
                if connectingPeer == peer {
                    connectingPeer = nil
                    move(.listening)
                }
                return
            }
            agreement = agreed
            problem = nil
            // A machine asks once its claim comes, next.
            if hello.machine {
                claiming = (peer, hello.name, agreed.code)
                return
            }
            connectingPeer = nil
            move(.asking(NearbyRequest(peer: peer, name: hello.name, code: agreed.code)))
        case .claim(let sealed):
            guard let waiting = claiming, waiting.peer == peer, let agreement else { return }
            claiming = nil
            // Only the device that showed the code can have sealed it.
            guard let text = agreement.open(sealed), let claim = NearbyClaim(text: text) else {
                Nearby.log.error("approval: a claim not sealed with the agreed key")
                self.agreement = nil
                connectingPeer = nil
                move(.listening)
                return
            }
            connectingPeer = nil
            move(.asking(NearbyRequest(peer: peer, name: waiting.name, code: waiting.code, machine: claim)))
        case .reply, .link, .declined:
            break
        }
    }

    /// Asks for your passkey, then sends the request's device the link. Closing Face ID leaves
    /// the request to approve again; a failure says why, and leaves it to try again.
    func approve() async {
        guard case .asking(let request) = state, let agreement else { return }
        move(.approving(request))
        problem = nil
        defer { if stopsAfterApproving { stop() } }
        do {
            if let machine = request.machine {
                // Claiming asks for your passkey itself.
                try await claim(machine)
                guard state == .approving(request) else { return }
                self.agreement = nil
                move(.added(request.name))
                return
            }
            try await confirm()
            let sealed = try agreement.seal(try await share())
            // Stopped meanwhile: then nothing goes.
            guard state == .approving(request) else { return }
            transport.send(NearbyMessage.link(sealed: sealed).encoded, to: request.peer)
            self.agreement = nil
            move(.sent(request.name))
        } catch where isCancelled(error) {
            if state == .approving(request) { move(.asking(request)) }
        } catch {
            if state == .approving(request) {
                problem = describe(error)
                Nearby.log.error("approval: approving failed: \(self.problem ?? "", privacy: .public)")
                move(.asking(request))
            }
        }
    }

    /// Tells the new device no, and ignores it for `ignoreFor`.
    func notNow() {
        guard case .asking(let request) = state else { return }
        transport.send(NearbyMessage.declined.encoded, to: request.peer)
        let until = now().addingTimeInterval(Self.ignoreFor)
        for key in [request.peer.id, request.peer.name, request.name] { ignored[key] = until }
        agreement = nil
        problem = nil
        move(.listening)
    }

    /// Hears every device again: opening Add › A device of yours asks for one.
    func forgive() {
        ignored = [:]
    }

    /// Back to listening once the card of a link sent, or of a request dropped, closes.
    func resume() {
        switch state {
        case .sent, .added, .dropped: move(.listening)
        case .off, .listening, .connecting, .asking, .approving, .failed: break
        }
    }

    /// The card closed without an answer: Not now for a request, done for a link sent or a
    /// request dropped.
    func dismiss() {
        switch state {
        case .asking: notNow()
        case .sent, .added, .dropped: resume()
        case .off, .listening, .connecting, .approving, .failed: break
        }
    }
}

/// The new device, while Welcome waits on a device of yours nearby: it searches, says hello
/// to the first device of yours it finds, shows the code both screens show, and once that
/// device sends the link, hands it to `joined`, which signs in to the machines as a scanned one
/// would. Every step shows, and so does every way it ends: nothing found yet, found but not
/// connected, declined, gone, or failed, each with what to do.
@MainActor @Observable
final class NearbyJoin {
    enum State: Equatable {
        case off
        case searching
        /// Nothing found after `searchFor`: it still searches, and says what to check.
        case notFound
        /// Found the device of this name, and connecting to it.
        case connecting(String)
        /// The device of this name did not connect, or answer, within `connectFor`.
        case unreachable(String)
        /// Found the device of this name: check it shows `code`, then approve there.
        case matching(name: String, code: String)
        /// The link came from the device of this name.
        case joined(String)
        /// The device of this name declined.
        case declined(String)
        /// The device of this name went away before it finished.
        case lost(String)
        case failed(String)
    }

    /// How long it searches before it says what to check.
    static let searchFor: TimeInterval = 15
    /// How long a device found has to connect and answer.
    static let connectFor: TimeInterval = 10

    private(set) var state = State.off
    /// This device's name, as the other shows it.
    let name: String
    private let transport: NearbyTransport
    private let joined: @MainActor (FleetLink) -> Void
    /// A Mac's claim, when it joins as a machine: sent once the codes are agreed, in place of
    /// waiting for a link.
    private let claim: NearbyClaim?
    private let after: NearbyAfter
    /// The device of yours being asked, and this side's half for it.
    @ObservationIgnored private var peer: NearbyPeer?
    @ObservationIgnored private var mine = NearbyHalf()
    @ObservationIgnored private var agreement: NearbyAgreement?
    /// Counts state changes, so a timeout armed in one state does nothing in a later one.
    @ObservationIgnored private var epoch = 0

    init(transport: NearbyTransport, name: String, claim: NearbyClaim? = nil, after: @escaping NearbyAfter = Nearby.after,
         joined: @escaping @MainActor (FleetLink) -> Void) {
        self.transport = transport
        self.name = name
        self.claim = claim
        self.after = after
        self.joined = joined
    }

    func start() {
        guard state == .off else { return }
        move(.searching)
        transport.start { [weak self] in self?.handle($0) }
    }

    func stop() {
        guard state != .off else { return }
        move(.off)
        forget()
        transport.stop()
    }

    /// Searches afresh: Try Again.
    func retry() {
        stop()
        start()
    }

    private func forget() {
        peer = nil
        agreement = nil
        mine = NearbyHalf()
    }

    private func move(_ next: State) {
        guard next != state else { return }
        epoch += 1
        Nearby.log.info("join: \(next.kind, privacy: .public) \(next.detail, privacy: .private)")
        state = next
        let armed = epoch
        switch next {
        case .searching:
            after(Self.searchFor) { [weak self] in
                guard let self, self.epoch == armed else { return }
                self.move(.notFound)
            }
        case .connecting(let name):
            after(Self.connectFor) { [weak self] in
                guard let self, self.epoch == armed else { return }
                self.end(.unreachable(name))
            }
        default:
            break
        }
    }

    /// Whether it still hears the transport: searching, or talking to a device found.
    private var hears: Bool {
        switch state {
        case .searching, .notFound, .connecting, .matching: true
        case .off, .unreachable, .joined, .declined, .lost, .failed: false
        }
    }

    func handle(_ event: NearbyEvent) {
        guard hears else { return }
        switch event {
        case .found(let found):
            // The first device found is shown; the first to connect is asked.
            guard peer == nil, state == .searching || state == .notFound else { return }
            move(.connecting(found.name))
        case .connected(let found):
            // The first device connected is asked; any other waits until it is gone.
            guard peer == nil else { return }
            peer = found
            move(.connecting(found.name))
            transport.send(NearbyMessage.hello(name: name, key: mine.publicKey, commitment: mine.commitment,
                                               machine: claim == nil ? nil : true).encoded, to: found)
        case .received(let data, let from):
            guard from == peer, let message = NearbyMessage(data) else { return }
            received(message, from: from)
        case .lost(let gone):
            guard gone == peer else { return }
            end(.lost(gone.name))
        case .failed(let why):
            end(.failed(why))
        }
    }

    private func received(_ message: NearbyMessage, from peer: NearbyPeer) {
        Nearby.log.info("join: received \(message.kind, privacy: .public)")
        switch message {
        case .reply(let key, let nonce):
            guard agreement == nil,
                  let agreed = NearbyAgreement(mine: mine, theirs: key, joiner: (mine.publicKey, mine.nonce),
                                               approver: (key, nonce)) else { return }
            agreement = agreed
            move(.matching(name: peer.name, code: agreed.code))
            transport.send(NearbyMessage.reveal(nonce: mine.nonce).encoded, to: peer)
            if let claim, let sealed = try? agreed.seal(claim.text) {
                transport.send(NearbyMessage.claim(sealed: sealed).encoded, to: peer)
            }
        case .link(let sealed):
            // A machine takes no link: it signs in once approved.
            guard let agreement, claim == nil else { return }
            guard let text = agreement.open(sealed), case .fleet(let link)? = pairLink(in: text) else {
                end(.failed("\(peer.name) sent something that is not a link to your machines."))
                return
            }
            end(.joined(peer.name))
            joined(link)
        case .declined:
            end(.declined(peer.name))
        case .hello, .reveal, .claim:
            break
        }
    }

    private func end(_ state: State) {
        move(state)
        forget()
        transport.stop()
    }
}

extension NearbyJoin.State {
    /// The status line: what it is doing, or how it ended.
    var line: String {
        switch self {
        case .off, .searching: "Looking for your iPhone or Mac nearby…"
        case .notFound: "No device found yet"
        case .connecting(let name): "Found \(name). Connecting…"
        case .unreachable(let name): "Couldn’t connect to \(name)"
        case .matching: "Compare this code"
        case .joined(let name): "\(name) sent your machines."
        case .declined(let name): "\(name) declined"
        case .lost(let name): "Lost \(name)"
        case .failed: "Couldn’t get your machines"
        }
    }

    /// What to do about it, where there is something to do.
    var help: String? {
        switch self {
        case .off, .searching, .connecting, .joined: nil
        case .notFound:
            "Open herder on your iPhone or Mac, keep it on screen, and turn on Wi-Fi and Bluetooth on both. "
                + "Check Settings › Privacy & Security › Local Network › herder."
        case .unreachable(let name):
            "Keep herder open on \(name), with both devices close and Wi-Fi and Bluetooth on, then try again. "
                + "Check Settings › Privacy & Security › Local Network › herder on both."
        case .matching(let name, _): "Check that \(name) shows the same code, then approve there."
        case .declined: "Try again to ask again, or use a QR code or link instead."
        case .lost(let name): "The connection dropped before it finished. Keep herder open on \(name), close to this device, then try again."
        case .failed(let why): why
        }
    }

    /// Whether Try Again helps.
    var retries: Bool {
        switch self {
        case .notFound, .unreachable, .declined, .lost, .failed: true
        case .off, .searching, .connecting, .matching, .joined: false
        }
    }

    /// For the log: the state, without its names.
    var kind: String {
        switch self {
        case .off: "off"
        case .searching: "searching"
        case .notFound: "not found"
        case .connecting: "connecting"
        case .unreachable: "unreachable"
        case .matching: "matching"
        case .joined: "joined"
        case .declined: "declined"
        case .lost: "lost"
        case .failed: "failed"
        }
    }

    /// For the log: the device's name, or why it failed. Never the code.
    var detail: String {
        switch self {
        case .off, .searching, .notFound: ""
        case .connecting(let name), .unreachable(let name), .joined(let name), .declined(let name), .lost(let name): name
        case .matching(let name, _): name
        case .failed(let why): why
        }
    }
}

extension NearbyApproval.State {
    /// Whether its card ends with Done: a link sent, or a request dropped.
    var closes: Bool {
        switch self {
        case .sent, .added, .dropped: true
        case .off, .listening, .connecting, .asking, .approving, .failed: false
        }
    }

    /// For the log: the state, without its names.
    var kind: String {
        switch self {
        case .off: "off"
        case .listening: "listening"
        case .connecting: "connecting"
        case .asking: "asking"
        case .approving: "approving"
        case .sent: "sent"
        case .added: "added"
        case .dropped: "dropped"
        case .failed: "failed"
        }
    }

    /// For the log: the device's name, or why it failed. Never the code.
    var detail: String {
        switch self {
        case .off, .listening: ""
        case .connecting(let name), .sent(let name), .added(let name), .dropped(let name): name
        case .asking(let request), .approving(let request): request.name
        case .failed(let why): why
        }
    }
}

extension NearbyApproval {
    /// Approving with your herder passkey, behind Face ID: it signs a challenge made here, which
    /// only proves you are at this device and approve; the machines then ask the new device for
    /// your passkey themselves.
    static func passkey(_ authenticator: @escaping @MainActor () -> Authenticator = { passkeyAuthenticator() }) -> Confirm {
        { _ = try await authenticator().assert(challenge: NearbyHalf().nonce) }
    }
}
