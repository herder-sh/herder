import CryptoKit
import Foundation
import Herder
import Observation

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

/// A device found nearby, as the transport names it.
struct NearbyPeer: Hashable, Sendable {
    /// Unique among the peers of one transport.
    let id: String
    /// The device's name, as it gives it: "Tomas’s MacBook Pro".
    let name: String
}

/// What a transport reports, on the main actor.
enum NearbyEvent: Sendable {
    /// A peer is connected: messages to it go through from now.
    case connected(NearbyPeer)
    case received(Data, from: NearbyPeer)
    /// A peer is gone.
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

/// What the two devices say, in order: the new device's hello, the reply, the new device's
/// nonce, then the link or a refusal.
enum NearbyMessage: Codable, Equatable {
    /// From the new device: its name, its public key, and the hash of its nonce.
    case hello(name: String, key: Data, commitment: Data)
    /// From the device of yours: its public key and nonce.
    case reply(key: Data, nonce: Data)
    /// From the new device: its nonce, which must hash to its commitment.
    case reveal(nonce: Data)
    /// From the device of yours, once approved: the fleet link, sealed with the agreed key.
    case link(sealed: Data)
    /// From the device of yours: the person declined.
    case declined

    var encoded: Data { (try? JSONEncoder().encode(self)) ?? Data() }

    init?(_ data: Data) {
        guard let message = try? JSONDecoder().decode(Self.self, from: data) else { return nil }
        self = message
    }
}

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
}

/// The device of yours, while herder is in the foreground on it: it listens for a new device
/// nearby, pops up its request with the code both screens show, and once you approve with your
/// passkey sends it the link to your machines, with a fresh sign-in pass. It never approves by
/// itself. Not now tells the new device no and ignores it for ten minutes. Before `start()`,
/// after `stop()` and in the background it hears nothing.
@MainActor @Observable
final class NearbyApproval {
    enum State: Equatable {
        /// Not listening: herder is in the background, or has nothing to share.
        case off
        case listening
        /// A new device asks, and waits for you.
        case asking(NearbyRequest)
        /// You approved: Face ID, then the link.
        case approving(NearbyRequest)
        /// The link went to the device of this name.
        case sent(String)
        /// The transport cannot run, such as without local network access.
        case failed(String)
    }

    /// Asks you to approve, with your passkey: throws when you cancel.
    typealias Confirm = @MainActor () async throws -> Void
    /// The fleet link to send, as text.
    typealias Share = @MainActor () async throws -> String

    /// How long Not now ignores a device.
    static let ignoreFor: TimeInterval = 10 * 60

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
    private let now: () -> Date
    /// Each peer that said hello: its key and commitment, and this side's half for it.
    @ObservationIgnored private var hellos: [NearbyPeer: (name: String, key: Data, commitment: Data, mine: NearbyHalf)] = [:]
    /// The agreement with the peer asking.
    @ObservationIgnored private var agreement: NearbyAgreement?
    /// The devices Not now ignores, by peer id and by the name they give, until when. By name too,
    /// as a device that searches again comes back as a new peer.
    @ObservationIgnored private var ignored: [String: Date] = [:]

    init(transport: NearbyTransport, confirm: @escaping Confirm, share: @escaping Share,
         now: @escaping () -> Date = Date.init) {
        self.transport = transport
        self.confirm = confirm
        self.share = share
        self.now = now
    }

    var request: NearbyRequest? {
        switch state {
        case .asking(let request), .approving(let request): request
        case .off, .listening, .sent, .failed: nil
        }
    }

    /// Whether its card is up on its own: a request to answer, or the link just sent.
    var popsUp: Bool {
        switch state {
        case .asking, .approving, .sent: true
        case .off, .listening, .failed: false
        }
    }

    /// Listens while herder is in the foreground, and only then.
    func foreground(_ active: Bool) {
        if active { start() } else { stop() }
    }

    func start() {
        guard state == .off else { return }
        state = .listening
        transport.start { [weak self] in self?.handle($0) }
    }

    func stop() {
        guard state != .off else { return }
        state = .off
        problem = nil
        hellos = [:]
        agreement = nil
        transport.stop()
    }

    func handle(_ event: NearbyEvent) {
        // Stopped, it hears nothing, whatever a transport still delivers.
        guard state != .off else { return }
        switch event {
        case .connected: break
        case .received(let data, let peer):
            guard let message = NearbyMessage(data) else { return }
            received(message, from: peer)
        case .lost(let peer):
            hellos[peer] = nil
            if request?.peer == peer, case .asking = state {
                agreement = nil
                problem = nil
                state = .listening
            }
        case .failed(let why):
            state = .failed(why)
        }
    }

    private func isIgnored(_ keys: [String]) -> Bool {
        let now = now()
        ignored = ignored.filter { $0.value > now }
        return keys.contains { ignored[$0] != nil }
    }

    private func received(_ message: NearbyMessage, from peer: NearbyPeer) {
        switch message {
        case .hello(let name, let key, let commitment):
            // One request at a time; a second one waits until the first is done.
            guard request == nil, hellos[peer] == nil, !isIgnored([peer.id, peer.name, name]) else { return }
            let mine = NearbyHalf()
            hellos[peer] = (name, key, commitment, mine)
            transport.send(NearbyMessage.reply(key: mine.publicKey, nonce: mine.nonce).encoded, to: peer)
        case .reveal(let nonce):
            guard request == nil, let hello = hellos.removeValue(forKey: peer) else { return }
            // A nonce that is not the one committed to is a device trying to steer the code.
            guard Nearby.commitment(nonce) == hello.commitment,
                  let agreed = NearbyAgreement(mine: hello.mine, theirs: hello.key,
                                               joiner: (hello.key, nonce),
                                               approver: (hello.mine.publicKey, hello.mine.nonce)) else { return }
            agreement = agreed
            problem = nil
            state = .asking(NearbyRequest(peer: peer, name: hello.name, code: agreed.code))
        case .reply, .link, .declined:
            break
        }
    }

    /// Asks for your passkey, then sends the request's device the link. Closing Face ID leaves
    /// the request to approve again; a failure says why, and leaves it to try again.
    func approve() async {
        guard case .asking(let request) = state, let agreement else { return }
        state = .approving(request)
        problem = nil
        do {
            try await confirm()
            let sealed = try agreement.seal(try await share())
            // Stopped meanwhile: then nothing goes.
            guard state == .approving(request) else { return }
            transport.send(NearbyMessage.link(sealed: sealed).encoded, to: request.peer)
            self.agreement = nil
            state = .sent(request.name)
        } catch where isCancelled(error) {
            if state == .approving(request) { state = .asking(request) }
        } catch {
            if state == .approving(request) {
                problem = describe(error)
                state = .asking(request)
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
        state = .listening
    }

    /// Hears every device again: opening Add › A device of yours asks for one.
    func forgive() {
        ignored = [:]
    }

    /// Back to listening once the sent link's card closes.
    func resume() {
        if case .sent = state { state = .listening }
    }

    /// The card closed without an answer: Not now for a request, done for a link sent.
    func dismiss() {
        switch state {
        case .asking: notNow()
        case .sent: resume()
        case .off, .listening, .approving, .failed: break
        }
    }
}

/// The new device, while Welcome waits on a device of yours nearby: it searches, says hello
/// to the first device of yours it finds, shows the code both screens show, and once that
/// device sends the link, hands it to `joined`, which signs in to the machines as a scanned one
/// would.
@MainActor @Observable
final class NearbyJoin {
    enum State: Equatable {
        case off
        case searching
        /// Found the device of this name: check it shows `code`, then approve there.
        case matching(name: String, code: String)
        /// The link came from the device of this name.
        case joined(String)
        /// The device of this name declined.
        case declined(String)
        case failed(String)
    }

    private(set) var state = State.off
    /// This device's name, as the other shows it.
    let name: String
    private let transport: NearbyTransport
    private let joined: @MainActor (FleetLink) -> Void
    /// The device of yours being asked, and this side's half for it.
    @ObservationIgnored private var peer: NearbyPeer?
    @ObservationIgnored private var mine = NearbyHalf()
    @ObservationIgnored private var agreement: NearbyAgreement?

    init(transport: NearbyTransport, name: String, joined: @escaping @MainActor (FleetLink) -> Void) {
        self.transport = transport
        self.name = name
        self.joined = joined
    }

    func start() {
        guard state == .off else { return }
        state = .searching
        transport.start { [weak self] in self?.handle($0) }
    }

    func stop() {
        guard state != .off else { return }
        state = .off
        forget()
        transport.stop()
    }

    private func forget() {
        peer = nil
        agreement = nil
        mine = NearbyHalf()
    }

    func handle(_ event: NearbyEvent) {
        guard state == .searching || isMatching else { return }
        switch event {
        case .connected(let found):
            // The first device found is asked; any other waits until it is gone.
            guard peer == nil else { return }
            peer = found
            transport.send(NearbyMessage.hello(name: name, key: mine.publicKey, commitment: mine.commitment).encoded, to: found)
        case .received(let data, let from):
            guard from == peer, let message = NearbyMessage(data) else { return }
            received(message, from: from)
        case .lost(let gone):
            guard gone == peer else { return }
            forget()
            state = .searching
        case .failed(let why):
            state = .failed(why)
            forget()
            transport.stop()
        }
    }

    private var isMatching: Bool {
        if case .matching = state { true } else { false }
    }

    private func received(_ message: NearbyMessage, from peer: NearbyPeer) {
        switch message {
        case .reply(let key, let nonce):
            guard agreement == nil,
                  let agreed = NearbyAgreement(mine: mine, theirs: key, joiner: (mine.publicKey, mine.nonce),
                                               approver: (key, nonce)) else { return }
            agreement = agreed
            state = .matching(name: peer.name, code: agreed.code)
            transport.send(NearbyMessage.reveal(nonce: mine.nonce).encoded, to: peer)
        case .link(let sealed):
            guard let agreement else { return }
            guard let text = agreement.open(sealed), case .fleet(let link)? = pairLink(in: text) else {
                end(.failed("\(peer.name) sent something that is not a link to your machines."))
                return
            }
            end(.joined(peer.name))
            joined(link)
        case .declined:
            end(.declined(peer.name))
        case .hello, .reveal:
            break
        }
    }

    private func end(_ state: State) {
        self.state = state
        forget()
        transport.stop()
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
