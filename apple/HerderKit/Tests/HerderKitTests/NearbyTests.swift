import AuthenticationServices
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Approving a new device from one nearby, over fake transports: no radio.
@MainActor struct NearbyTests {
    static let link = FleetLink(
        person: FleetPerson(name: "Tomas", passkeys: ["Y3JlZC0x"]),
        machines: [FleetMachine(hosts: ["192.168.1.20:7447"], fingerprint: String(repeating: "ab", count: 32), name: "devbox")])

    /// Your iPhone with Add a device open, and a new Mac on Welcome, in the air between them.
    @MainActor final class Pair {
        let air = FakeAir()
        let clock = FakeClock()
        let phone: FakeTransport
        let mac: FakeTransport
        let approval: NearbyApproval
        let join: NearbyJoin
        var joined: [FleetLink] = []
        var confirmed = 0
        var shared = 0
        /// The machines approved, as the iPhone's claim got them.
        var claimed: [NearbyClaim] = []
        /// Runs while your passkey's Face ID sheet is up.
        var whileConfirming: (@MainActor (Pair) -> Void)?

        /// `approver` is the device of yours, `joiner` the new one, by the names they give.
        /// With `machine`, the new Mac joins as a machine with that claim.
        init(approver: String = "Tomas’s iPhone", joiner: String = "Studio Mac", machine: NearbyClaim? = nil,
             confirm: NearbyApproval.Confirm? = nil) {
            phone = air.transport(approver)
            mac = air.transport(joiner)
            var me: Pair?
            approval = NearbyApproval(transport: phone, confirm: {
                me?.confirmed += 1
                if let me { me.whileConfirming?(me) }
                try await confirm?()
            }, share: {
                me?.shared += 1
                return fleetLinkToString(link: NearbyTests.link)
            }, claim: { claim in
                try await confirm?()
                me?.claimed.append(claim)
            }, after: clock.after)
            join = NearbyJoin(transport: mac, name: joiner, claim: machine, after: clock.after) { me?.joined.append($0) }
            me = self
        }

        func meet() {
            approval.start()
            join.start()
            air.connect(phone, mac)
            air.flush()
        }
    }

    @Test func bothScreensShowTheSameCodeAndApprovingSignsInFromTheLink() async throws {
        let pair = Pair()
        pair.meet()
        let request = try #require(pair.approval.request)
        #expect(request.name == "Studio Mac")
        #expect(pair.join.state == .matching(name: "Tomas’s iPhone", code: request.code))
        #expect(request.code.wholeMatch(of: /\d{3} \d{3}/) != nil)
        #expect(pair.joined.isEmpty && pair.shared == 0, "nothing goes before you approve")

        await pair.approval.approve()
        pair.air.flush()
        #expect(pair.confirmed == 1 && pair.shared == 1)
        #expect(pair.approval.state == .sent("Studio Mac"))
        #expect(pair.join.state == .joined("Tomas’s iPhone"))
        #expect(pair.joined.map { $0.machines.map(\.name) } == [["devbox"]])
        #expect(pair.mac.stops == 1, "the new device stops searching once it has the link")
    }

    /// What a Mac on Run agents here relays: its daemon's own link, and its app's login code.
    static let claim = NearbyClaim(
        ApprovalRequest(kind: .machine, name: "studio", code: "K7Q-4PD", fingerprint: String(repeating: "cd", count: 32),
                        hosts: ["192.168.1.30:7447"]),
        login: "ABC-DEF")

    @Test func aMacJoiningAsAMachineIsClaimedWithItsLoginOnApproval() async throws {
        let pair = Pair(machine: Self.claim)
        pair.meet()
        let request = try #require(pair.approval.request)
        #expect(request.name == "Studio Mac" && request.machine == Self.claim)
        #expect(pair.join.state == .matching(name: "Tomas’s iPhone", code: request.code), "the same code on both")
        #expect(pair.claimed.isEmpty, "nothing is claimed before you approve")

        await pair.approval.approve()
        pair.air.flush()
        #expect(pair.claimed == [Self.claim])
        #expect(pair.claimed.first?.request == Self.claim.request)
        #expect(pair.confirmed == 0 && pair.shared == 0, "a machine gets no fleet link")
        #expect(pair.approval.state == .added("Studio Mac"))
    }

    @Test func aClaimSealedWithAnotherKeyAsksNothing() throws {
        let pair = Pair()
        pair.approval.start()
        let mac = pair.mac.peer
        let mine = NearbyHalf()
        pair.approval.handle(.received(NearbyMessage.hello(name: "Studio Mac", key: mine.publicKey, commitment: mine.commitment,
                                                           machine: true).encoded, from: mac))
        pair.approval.handle(.received(NearbyMessage.reveal(nonce: mine.nonce).encoded, from: mac))
        #expect(pair.approval.request == nil, "a machine asks once its claim comes")
        let stranger = NearbyHalf(), other = NearbyHalf()
        let wrong = try #require(NearbyAgreement(mine: stranger, theirs: other.publicKey, joiner: (other.publicKey, other.nonce),
                                                 approver: (stranger.publicKey, stranger.nonce)))
        pair.approval.handle(.received(NearbyMessage.claim(sealed: try wrong.seal(Self.claim.text)).encoded, from: mac))
        #expect(pair.approval.request == nil && pair.approval.state == .listening)
        #expect(pair.claimed.isEmpty)
    }

    @Test func closingFaceIDLeavesTheMachineToApprove() async throws {
        let pair = Pair(machine: Self.claim) { throw ASAuthorizationError(.canceled) }
        pair.meet()
        let request = try #require(pair.approval.request)
        await pair.approval.approve()
        #expect(pair.approval.state == .asking(request))
        #expect(pair.claimed.isEmpty)
    }

    @Test func aClosedSheetHearsNoRequest() {
        let pair = Pair()
        // Add a device not open: the new device searches, and nobody answers.
        pair.join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        #expect(pair.approval.state == .off)
        #expect(pair.phone.sent.isEmpty && pair.phone.starts == 0)
        #expect(pair.join.state == .connecting("Tomas’s iPhone"), "connected, and no answer")

        // Opened, then closed: a hello still delivered gets no reply.
        pair.approval.start()
        pair.approval.stop()
        #expect(pair.phone.stops == 1)
        let hello = NearbyHalf()
        pair.approval.handle(.received(NearbyMessage.hello(name: "Studio Mac", key: hello.publicKey, commitment: hello.commitment).encoded,
                                       from: pair.mac.peer))
        #expect(pair.phone.sent.isEmpty && pair.approval.state == .off)
    }

    @Test func closingTheSheetWhileAskingSendsNothing() async {
        let pair = Pair()
        pair.meet()
        pair.approval.stop()
        await pair.approval.approve()
        #expect(pair.shared == 0 && pair.approval.state == .off)
    }

    @Test func closingFaceIDLeavesTheRequestAndSendsNothing() async {
        let pair = Pair { throw ASAuthorizationError(.canceled) }
        pair.meet()
        let request = pair.approval.request
        await pair.approval.approve()
        pair.air.flush()
        #expect(pair.shared == 0, "no link without your passkey")
        #expect(pair.approval.state == .asking(request!))
        #expect(pair.joined.isEmpty)
    }

    @Test func notNowTellsTheNewDevice() {
        let pair = Pair()
        pair.meet()
        pair.approval.notNow()
        pair.air.flush()
        #expect(pair.approval.state == .listening)
        #expect(pair.join.state == .declined("Tomas’s iPhone"))
        #expect(pair.shared == 0 && pair.joined.isEmpty)
    }

    /// A new device that reveals a nonce other than the one it committed to could steer the
    /// code: no request comes of it.
    @Test func aNonceThatIsNotTheCommittedOneIsRefused() throws {
        let pair = Pair()
        pair.approval.start()
        let mac = pair.mac.peer
        let mine = NearbyHalf()
        pair.approval.handle(.received(NearbyMessage.hello(name: "Studio Mac", key: mine.publicKey, commitment: mine.commitment).encoded, from: mac))
        #expect(pair.phone.sent.count == 1, "the reply")
        pair.approval.handle(.received(NearbyMessage.reveal(nonce: NearbyHalf().nonce).encoded, from: mac))
        #expect(pair.approval.state == .listening)
    }

    @Test func aLinkSealedWithAnotherKeyIsRefused() throws {
        let pair = Pair()
        pair.meet()
        let stranger = NearbyHalf(), other = NearbyHalf()
        let wrong = try #require(NearbyAgreement(mine: stranger, theirs: other.publicKey, joiner: (other.publicKey, other.nonce),
                                                 approver: (stranger.publicKey, stranger.nonce)))
        let sealed = try wrong.seal(fleetLinkToString(link: Self.link))
        pair.join.handle(.received(NearbyMessage.link(sealed: sealed).encoded, from: pair.phone.peer))
        #expect(pair.join.state == .failed("Tomas’s iPhone sent something that is not a link to your machines."))
        #expect(pair.joined.isEmpty)
    }

    /// A device between the two, posing as each to the other, completes two pairings of its
    /// own: the two screens then show different codes, which is what you check.
    @Test func aDeviceInTheMiddleGetsTwoDifferentCodes() {
        let air = FakeAir()
        let phone = air.transport("Tomas’s iPhone"), mac = air.transport("Studio Mac")
        let towardPhone = air.transport("Studio Mac"), towardMac = air.transport("Tomas’s iPhone")
        let approval = NearbyApproval(transport: phone, confirm: {}, share: { "" }, claim: { _ in })
        let join = NearbyJoin(transport: mac, name: "Studio Mac") { _ in }
        let fakeJoin = NearbyJoin(transport: towardPhone, name: "Studio Mac") { _ in }
        let fakeApproval = NearbyApproval(transport: towardMac, confirm: {}, share: { "" }, claim: { _ in })
        approval.start()
        join.start()
        fakeJoin.start()
        fakeApproval.start()
        air.connect(phone, towardPhone)
        air.connect(towardMac, mac)
        air.flush()
        guard case .matching(_, let onMac) = join.state, let onPhone = approval.request?.code else {
            Issue.record("both pairings should reach their codes")
            return
        }
        // One in a million they match by chance; the commitment keeps the middle from choosing.
        #expect(onMac != onPhone)
    }

    /// A device that goes away mid-handshake says so on both screens, rather than vanishing:
    /// the new device offers Try Again, the device of yours pops up a card until closed.
    @Test func aDeviceThatGoesAwayMidHandshakeSaysSoOnBothScreens() {
        let pair = Pair()
        pair.meet()
        pair.air.lose(pair.phone, pair.mac)
        #expect(pair.join.state == .lost("Tomas’s iPhone"))
        #expect(pair.join.state.retries && pair.mac.stops == 1)
        #expect(pair.join.state.help?.contains("dropped before it finished") == true)
        #expect(pair.approval.state == .dropped("Studio Mac") && pair.approval.popsUp)
        pair.approval.dismiss()
        #expect(pair.approval.state == .listening && !pair.approval.popsUp)

        pair.join.retry()
        #expect(pair.join.state == .searching && pair.mac.starts == 2)
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        #expect(pair.approval.request != nil, "asked again after Try Again")
    }

    /// Nothing found in 15 s: it says what to check, and keeps looking.
    @Test func nothingFoundSaysWhatToCheckAndKeepsLooking() {
        let pair = Pair()
        pair.join.start()
        pair.clock.pass(NearbyJoin.connectFor)
        #expect(pair.join.state == .searching, "only after 15 s")
        pair.clock.pass(NearbyJoin.searchFor)
        #expect(pair.join.state == .notFound)
        #expect(pair.join.state.line == "No device found yet")
        #expect(pair.join.state.help == "Open herder on your iPhone or Mac, keep it on screen, and turn on Wi-Fi and Bluetooth on both. "
            + "Check Settings › Privacy & Security › Local Network › herder.")
        #expect(pair.mac.stops == 0, "still looking")
        // The device of yours comes up later: it goes on from there.
        pair.approval.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        guard case .matching = pair.join.state else {
            Issue.record("found after the hint, it should reach the code: \(pair.join.state)")
            return
        }
    }

    /// Found, but not connected within 10 s: it names the device and says what to do.
    @Test func foundButNotConnectedSaysSo() {
        let pair = Pair()
        pair.join.start()
        pair.air.find(pair.mac, pair.phone)
        #expect(pair.join.state == .connecting("Tomas’s iPhone"))
        #expect(pair.join.state.line == "Found Tomas’s iPhone. Connecting…")
        pair.clock.pass(NearbyJoin.searchFor)
        #expect(pair.join.state == .connecting("Tomas’s iPhone"), "the search's timeout is over once found")
        pair.clock.pass(NearbyJoin.connectFor)
        #expect(pair.join.state == .unreachable("Tomas’s iPhone"))
        #expect(pair.join.state.line == "Couldn’t connect to Tomas’s iPhone")
        #expect(pair.join.state.help?.contains("Keep herder open on Tomas’s iPhone") == true)
        #expect(pair.join.state.retries && pair.mac.stops == 1)
    }

    /// Connected, but the other side never answers the hello: the same.
    @Test func connectedWithNoAnswerSaysSo() {
        let pair = Pair()
        pair.join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        pair.clock.pass(NearbyJoin.connectFor)
        #expect(pair.join.state == .unreachable("Tomas’s iPhone"))
    }

    /// Timeouts armed on the way do nothing once the code shows.
    @Test func noTimeoutEndsTheCode() {
        let pair = Pair()
        pair.meet()
        let code = pair.approval.request?.code
        pair.clock.pass(NearbyJoin.connectFor)
        pair.clock.pass(NearbyJoin.searchFor)
        #expect(pair.join.state == .matching(name: "Tomas’s iPhone", code: code ?? ""))
        #expect(pair.approval.state == .asking(pair.approval.request!))
    }

    @Test func aTransportThatCannotRunSaysWhyAndTriesAgain() {
        let pair = Pair()
        pair.join.start()
        pair.join.handle(.failed("Can’t look for devices nearby."))
        #expect(pair.join.state == .failed("Can’t look for devices nearby."))
        #expect(pair.join.state.line == "Couldn’t get your machines" && pair.join.state.help == "Can’t look for devices nearby.")
        #expect(pair.join.state.retries)
        pair.join.retry()
        #expect(pair.join.state == .searching && pair.mac.starts == 2)

        pair.approval.start()
        pair.approval.handle(.failed("Can’t look for devices nearby."))
        #expect(pair.approval.state == .failed("Can’t look for devices nearby.") && !pair.approval.popsUp)
        pair.approval.retry()
        #expect(pair.approval.state == .listening && pair.phone.starts == 2)
    }

    /// The device of yours shows a device found while it connects, quietly, and pops up a card
    /// when it does not ask within 10 s.
    @Test func aDeviceFoundShowsAndOneThatNeverAsksPopsUpDropped() {
        let pair = Pair()
        pair.approval.start()
        pair.air.find(pair.phone, pair.mac)
        #expect(pair.approval.state == .connecting("Studio Mac") && !pair.approval.popsUp)
        pair.clock.pass(NearbyApproval.connectFor)
        #expect(pair.approval.state == .dropped("Studio Mac") && pair.approval.popsUp)
        pair.approval.resume()
        #expect(pair.approval.state == .listening)
    }

    @Test func declinedOffersTryAgain() {
        let pair = Pair()
        pair.meet()
        pair.approval.notNow()
        pair.air.flush()
        #expect(pair.join.state.line == "Tomas’s iPhone declined" && pair.join.state.retries)
    }

    /// In the foreground a request pops its card up by itself; nothing is approved until you do.
    @Test func aRequestPopsUpItsCardWhileInTheForeground() throws {
        let pair = Pair()
        pair.approval.foreground(true)
        #expect(pair.approval.state == .listening && !pair.approval.popsUp)
        pair.join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        #expect(pair.approval.popsUp)
        let code = try #require(pair.approval.request?.code)
        #expect(pair.join.state == .matching(name: "Tomas’s iPhone", code: code))
        #expect(pair.confirmed == 0 && pair.shared == 0, "never approves by itself")
    }

    /// In the background herder does not listen: nothing advertises, and nobody answers.
    @Test func theBackgroundHearsNothing() {
        let pair = Pair()
        pair.approval.foreground(true)
        pair.approval.foreground(false)
        #expect(pair.approval.state == .off && pair.phone.stops == 1)
        pair.join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        #expect(pair.phone.sent.isEmpty && !pair.approval.popsUp)
        #expect(pair.join.state == .connecting("Tomas’s iPhone"), "connected, and no answer")
        // Back in the foreground it listens again.
        pair.approval.foreground(true)
        #expect(pair.approval.state == .listening && pair.phone.starts == 2)
    }

    /// Only the background stops listening: the passkey's Face ID or Touch ID sheet makes the
    /// scene inactive, and that is still the foreground.
    @Test func onlyTheBackgroundIsOutOfTheForeground() {
        #expect(NearbyApproval.foreground(.active))
        #expect(NearbyApproval.foreground(.inactive))
        #expect(!NearbyApproval.foreground(.background))
    }

    /// Face ID makes the scene inactive while you approve: the transport stays up, and the link
    /// goes.
    @Test func faceIDDuringApprovingKeepsTheTransportUp() async {
        let pair = Pair()
        pair.approval.foreground(NearbyApproval.foreground(.active))
        pair.join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        pair.whileConfirming = { $0.approval.foreground(NearbyApproval.foreground(.inactive)) }
        await pair.approval.approve()
        pair.air.flush()
        #expect(pair.phone.stops == 0)
        #expect(pair.approval.state == .sent("Studio Mac"))
        #expect(pair.join.state == .joined("Tomas’s iPhone"))
    }

    /// The background while listening stops at once.
    @Test func theBackgroundWhileListeningStops() {
        let pair = Pair()
        pair.approval.foreground(NearbyApproval.foreground(.active))
        pair.approval.foreground(NearbyApproval.foreground(.background))
        #expect(pair.approval.state == .off && pair.phone.stops == 1)
    }

    /// The background while approving stops only once approving ends: the link still goes.
    @Test func theBackgroundWhileApprovingStopsOnceItEnds() async {
        let pair = Pair()
        pair.meet()
        var stopsWhileConfirming = -1
        pair.whileConfirming = {
            $0.approval.foreground(false)
            stopsWhileConfirming = $0.phone.stops
        }
        await pair.approval.approve()
        pair.air.flush()
        #expect(stopsWhileConfirming == 0, "not under Face ID")
        #expect(pair.join.state == .joined("Tomas’s iPhone"))
        #expect(pair.approval.state == .off && pair.phone.stops == 1)
    }

    /// Back in the foreground before approving ends, it keeps listening.
    @Test func theForegroundAgainWhileApprovingKeepsListening() async {
        let pair = Pair()
        pair.meet()
        pair.whileConfirming = {
            $0.approval.foreground(false)
            $0.approval.foreground(true)
        }
        await pair.approval.approve()
        #expect(pair.approval.state == .sent("Studio Mac") && pair.phone.stops == 0)
    }

    /// Not now ignores that device for ten minutes, even searching again as a new peer, then
    /// hears it again; Add › A device of yours hears it at once.
    @Test func notNowIgnoresTheDeviceForTenMinutes() {
        var now = Date(timeIntervalSince1970: 1_000_000)
        let air = FakeAir()
        let phone = air.transport("Tomas’s iPhone")
        let approval = NearbyApproval(transport: phone, confirm: {}, share: { "" }, claim: { _ in }, now: { now })
        approval.foreground(true)
        func ask() -> NearbyJoin {
            let mac = air.transport("Studio Mac")
            let join = NearbyJoin(transport: mac, name: "Studio Mac") { _ in }
            join.start()
            air.connect(phone, mac)
            air.flush()
            return join
        }
        _ = ask()
        #expect(approval.popsUp)
        approval.dismiss()
        air.flush()
        #expect(approval.state == .listening)
        now += 9 * 60
        _ = ask()
        #expect(!approval.popsUp, "asked again within ten minutes")
        now += 2 * 60
        _ = ask()
        #expect(approval.popsUp, "heard again after ten minutes")
        approval.notNow()
        approval.forgive()
        _ = ask()
        #expect(approval.popsUp, "Add › A device of yours hears it again at once")
    }

    /// A UI test's profile or fake fleet never listens: the system's local network prompt would
    /// cover the app it drives.
    @Test func aTestProfileOrFakeFleetNeverListens() {
        #expect(NearbyApproval.listens(in: [:]))
        #expect(!NearbyApproval.listens(in: ["HERDER_PROFILE": "ui-tests"]))
        #expect(!NearbyApproval.listens(in: ["HERDER_FAKE_FLEET": "herder://fleet?x"]))
    }

    @Test func theCodeIsSixDigitsInTwoGroups() {
        #expect(Nearby.code(Data(repeating: 0, count: 32)) == "000 000")
        #expect(Nearby.code(Data([0, 0, 0x03, 0xe8]) + Data(count: 28)) == "001 000")
        #expect(Nearby.code(Data([0, 0x0f, 0x42, 0x3f]) + Data(count: 28)) == "999 999")
    }

    @Test func welcomeWaitsOnANearbyDeviceAndGoesBack() {
        let flow = WelcomeFlow(name: "")
        flow.findNearby()
        #expect(flow.step == .nearby && flow.progress == nil)
        #expect(flow.yieldsToAMachine, "machines signed in from the link end Welcome")
        flow.back()
        #expect(flow.step == .choice)
    }
}

/// Fake transports in one room: what one sends, the peer it names receives on `flush()`.
final class FakeAir: @unchecked Sendable {
    fileprivate var queue: [(data: Data, from: FakeTransport, to: NearbyPeer)] = []
    private var transports: [FakeTransport] = []

    func transport(_ name: String) -> FakeTransport {
        let transport = FakeTransport(air: self, peer: NearbyPeer(id: "\(transports.count)", name: name))
        transports.append(transport)
        return transport
    }

    @MainActor func connect(_ one: FakeTransport, _ other: FakeTransport) {
        one.events?(.connected(other.peer))
        other.events?(.connected(one.peer))
    }

    /// `one` sees `other`: the new device found it, or the device of yours got its invitation.
    @MainActor func find(_ one: FakeTransport, _ other: FakeTransport) {
        one.events?(.found(other.peer))
    }

    @MainActor func lose(_ one: FakeTransport, _ other: FakeTransport) {
        one.events?(.lost(other.peer))
        other.events?(.lost(one.peer))
    }

    /// Delivers every message sent, and those sent in answer, in order.
    @MainActor func flush() {
        while !queue.isEmpty {
            let next = queue.removeFirst()
            transports.first { $0.peer == next.to }?.events?(.received(next.data, from: next.from.peer))
        }
    }
}

final class FakeTransport: NearbyTransport, @unchecked Sendable {
    let peer: NearbyPeer
    private unowned let air: FakeAir
    fileprivate(set) var events: (@MainActor @Sendable (NearbyEvent) -> Void)?
    private(set) var sent: [NearbyMessage] = []
    private(set) var starts = 0
    private(set) var stops = 0

    fileprivate init(air: FakeAir, peer: NearbyPeer) {
        self.air = air
        self.peer = peer
    }

    func start(_ events: @escaping @MainActor @Sendable (NearbyEvent) -> Void) {
        self.events = events
        starts += 1
    }

    func send(_ data: Data, to peer: NearbyPeer) {
        if let message = NearbyMessage(data) { sent.append(message) }
        air.queue.append((data, self, peer))
    }

    func stop() {
        events = nil
        stops += 1
    }
}

/// Timeouts that fire only when a test says that long went by.
@MainActor final class FakeClock {
    private var armed: [(seconds: TimeInterval, action: @MainActor @Sendable () -> Void)] = []

    var after: NearbyAfter {
        { [weak self] seconds, action in self?.armed.append((seconds, action)) }
    }

    /// Fires every timeout of `seconds` armed so far, as though that long went by.
    func pass(_ seconds: TimeInterval) {
        let due = armed.filter { $0.seconds == seconds }
        armed.removeAll { $0.seconds == seconds }
        for timer in due { timer.action() }
    }
}
