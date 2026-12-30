import AuthenticationServices
import Foundation
import Herder
@testable import HerderKit
import Testing

/// Add › A web browser: the code its page shows, looked up on your hub once whole and approved
/// with your passkey; which computers' browsers reach the hub; and the sign-in link for one
/// that runs no herder.
@MainActor struct AddBrowserTests {
    static let request = HerderKit.ApprovalRequest(
        kind: .login, name: "home-hub", code: "KQ7T4X", fingerprint: "ab", hosts: [],
        login: .known(client: "Chrome on macOS", address: nil, route: .direct, startedAt: "2096-10-02T07:15:00Z"))

    /// Case and separators don't matter, as the hub ignores them; only a whole code is one.
    @Test func aCodeIsWholeAtSixCharactersWhateverTheCaseOrSeparators() {
        #expect(BrowserSignIn.normalized("kq7-t4x") == "KQ7T4X")
        #expect(BrowserSignIn.normalized(" KQ7 T4X ") == "KQ7T4X")
        #expect(BrowserSignIn.normalized("KQ7·T4X") == "KQ7T4X")
        #expect(BrowserSignIn.normalized("KQ7-T4") == nil)
        #expect(BrowserSignIn.normalized("KQ7-T4XD") == nil)
        #expect(BrowserSignIn.normalized("") == nil)
    }

    /// Nothing is looked up until the code is whole; then the hub's answer shows: the browser,
    /// or that none waits with it.
    @Test func aWholeCodeIsLookedUpOnTheHub() async {
        var asked: [String] = []
        let signIn = BrowserSignIn(lookUp: { code in
            asked.append(code)
            guard code == "KQ7T4X" else { throw BrowserSignIn.NoBrowserWaiting() }
            return Self.request
        }, approve: { _ in })
        signIn.code = "kq7-t4"
        await signIn.settled()
        #expect(signIn.state == .typing)
        #expect(asked.isEmpty)

        signIn.code = "kq7-t4x"
        #expect(signIn.state == .lookingUp)
        await signIn.settled()
        #expect(signIn.state == .found(Self.request))
        #expect(asked == ["KQ7T4X"])

        signIn.code = "kq7-t4b"
        await signIn.settled()
        #expect(signIn.state == .missing)

        signIn.code = "kq7-t4"
        #expect(signIn.state == .typing, "editing the code starts again")
    }

    /// A look-up that fails for another reason says why.
    @Test func aLookUpThatFailsSaysWhy() async {
        let signIn = BrowserSignIn(lookUp: { _ in throw HerderError.Local(detail: "the hub is offline") },
                                   approve: { _ in })
        signIn.code = "KQ7T4X"
        await signIn.settled()
        guard case .failed(let why) = signIn.state else {
            Issue.record("expected a failure, got \(signIn.state)")
            return
        }
        #expect(why.contains("the hub is offline"))
    }

    /// Approve signs the browser in with your passkey; closing the passkey prompt leaves it to
    /// approve again, and a refusal says why under the details.
    @Test func approvingSignsTheBrowserIn() async {
        var outcome: Error?
        var approved: [HerderKit.ApprovalRequest] = []
        let signIn = BrowserSignIn(lookUp: { _ in Self.request }, approve: { request in
            if let outcome { throw outcome }
            approved.append(request)
        })
        signIn.code = "KQ7-T4X"
        await signIn.settled()

        outcome = ASAuthorizationError(.canceled)
        await signIn.approve()
        #expect(signIn.state == .found(Self.request))
        #expect(signIn.problem == nil)

        outcome = HerderError.Local(detail: "that passkey is not one the hub knows")
        await signIn.approve()
        #expect(signIn.state == .found(Self.request))
        #expect(signIn.problem?.contains("not one the hub knows") == true)

        outcome = nil
        await signIn.approve()
        #expect(signIn.state == .approved(Self.request))
        #expect(approved == [Self.request])
        #expect(AddBrowserView.client(Self.request) == "Chrome on macOS")
    }

    /// While the passkey prompt is up the field is locked; an approval that ends after the
    /// state moved on is not taken.
    @Test func anApprovalThatEndsLateIsNotTaken() async {
        var signIn: BrowserSignIn!
        signIn = BrowserSignIn(lookUp: { _ in Self.request }, approve: { _ in
            #expect(signIn.approving)
            signIn.code = ""
        })
        signIn.code = "KQ7-T4X"
        await signIn.settled()
        await signIn.approve()
        #expect(signIn.state == .typing)
        #expect(!signIn.approving)
    }

    /// The line under the field names the computers whose browsers reach the hub today: this Mac
    /// first, then the machines that run herder.
    @Test func theReachLineNamesTheComputersThatRunHerder() {
        #expect(AddBrowser.reach(hub: "home-hub", machines: ["build-box", "studio-mac"], thisMac: true)
            == "Browsers on this Mac, build-box and studio-mac reach home-hub: they run herder. On any other computer, install herder first.")
        #expect(AddBrowser.reach(hub: "home-hub", machines: ["studio-mac", "build-box"], thisMac: false)
            == "Browsers on studio-mac and build-box reach home-hub: they run herder. On any other computer, install herder first.")
        #expect(AddBrowser.reach(hub: "home-hub", machines: [], thisMac: true)
            == "Browsers on this Mac reach home-hub: it runs herder. On any other computer, install herder first.")
        #expect(AddBrowser.reach(hub: nil, machines: [], thisMac: false)
            == "A browser reaches your hub only on a computer that runs herder. Install herder there first.")
    }

    /// A sign-in link only while the hub has a `wss://` address a browser reaches: the
    /// `herder://fleet` link, percent-encoded, after `https://app.herder.sh/#join=`.
    @Test func aSignInLinkNeedsTheHubAtAWssAddress() throws {
        var hub = FleetMachine(hosts: ["192.168.1.2:7447"], fingerprint: String(repeating: "ab", count: 32), name: "home-hub")
        hub.pass = SignInPass(wireguard: nil, relay: nil)
        let box = FleetMachine(hosts: ["wss://box.example.com"], fingerprint: String(repeating: "cd", count: 32), name: "box")
        #expect(AddBrowser.signInLink(FleetLink(person: FleetJoinTests.person, machines: [hub, box])) == nil,
                "only the hub's addresses count")

        hub.hosts.append("wss://hub.example.com")
        let link = FleetLink(person: FleetJoinTests.person, machines: [hub, box])
        let signInLink = try #require(AddBrowser.signInLink(link))
        #expect(signInLink.hasPrefix("https://app.herder.sh/#join=herder%3A%2F%2Ffleet"))
        let encoded = String(signInLink.dropFirst("https://app.herder.sh/#join=".count))
        #expect(!encoded.contains("&") && !encoded.contains("=") && !encoded.contains("?"))
        #expect(encoded.removingPercentEncoding == fleetLinkToString(link: link))
    }

    @Test func askedSaysHowLongAgo() throws {
        let at = try #require(Timestamp.date("2096-10-02T07:15:00Z"))
        #expect(AddBrowser.asked("2096-10-02T07:15:00Z", now: at + 2) == "Just now")
        #expect(AddBrowser.asked("2096-10-02T07:15:00Z", now: at + 12) == "12 seconds ago")
        #expect(AddBrowser.asked("2096-10-02T07:15:00Z", now: at + 70) == "A minute ago")
        #expect(AddBrowser.asked("2096-10-02T07:15:00Z", now: at + 300) == "5 minutes ago")
    }

    /// Before the install, whether a computer on any network reaches the hub.
    @Test func theComputerStepSaysWhetherAComputerAnywhereReachesTheHub() {
        #expect(HubReach.anywhere("home-hub").line
            == "home-hub has Remote access on, so a computer on any network reaches it.")
        #expect(HubReach.homeOnly("home-hub").line
            == "home-hub is on your home network only. Put that computer on the same network, or turn on Remote access.")
    }
}
