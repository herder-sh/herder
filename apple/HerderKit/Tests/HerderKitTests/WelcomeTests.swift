import AuthenticationServices
import Foundation
import Herder
@testable import HerderKit
import Testing

@MainActor struct WelcomeTests {
    static let fingerprint = String(repeating: "ab", count: 32)
    static let own = "herder://own?host=192.168.1.20%3A7447&fp=\(fingerprint)&code=ROS-734&name=trash-can-01"

    @Test func theNewPathGoesNameMachineApproveAndBackAgain() {
        let flow = WelcomeFlow(name: "")
        #expect(flow.step == .choice && flow.progress == nil)
        flow.begin()
        #expect(flow.step == .name && flow.progress == 0)
        flow.confirmName()
        #expect(flow.step == .name, "a blank name goes no further")
        flow.name = "  Tomas "
        flow.confirmName()
        #expect(flow.step == .machine && flow.progress == 1)
        #expect(flow.person == "Tomas")
        flow.take("Scan the code, or open this link:\n\n\(Self.own)\n")
        #expect(flow.step == .approve && flow.progress == 2)
        #expect(flow.request?.name == "trash-can-01" && flow.request?.code == "ROS-734")
        flow.back()
        #expect(flow.step == .machine)
        flow.back()
        #expect(flow.step == .name && flow.person == "Tomas")
    }

    @Test func onlyANewMachinesLinkGoesOnToApprove() throws {
        let flow = WelcomeFlow(name: "Tomas")
        flow.step = .machine
        flow.take("")
        #expect(flow.problem == "Copy the herder://own link the machine prints, then paste it.")
        flow.take("hello")
        #expect(flow.problem == "That is not the herder://own link the machine prints.")
        flow.take(Self.own.replacingOccurrences(of: "herder://own", with: "herder://login"))
        #expect(flow.problem?.hasPrefix("That code signs a terminal in.") == true)
        #expect(flow.step == .machine)

        // Another device's code: you already use herder, so it signs in to those instead.
        flow.take(Self.shared)
        #expect(flow.step == .signIn && flow.problem == nil)
        #expect(flow.shared?.machines.map(\.name) == ["devbox"])
    }

    static let shared = fleetLinkToString(link: FleetLink(person: FleetPerson(name: "alice", passkeys: ["Y3JlZC0x"]), machines: [
        FleetMachine(hosts: ["100.64.0.1:7447"], fingerprint: fingerprint, name: "devbox"),
    ]))

    /// Already using herder: one way, from your other device nearby, and its code as the way
    /// round; both sign in here, in Welcome, which a machine signing in does not end.
    @Test func yourOtherDeviceSignsYouInInWelcome() {
        let flow = WelcomeFlow(name: "Tomas")
        flow.findNearby()
        #expect(flow.step == .nearby && flow.progress == nil)
        flow.useCode()
        #expect(flow.step == .code)
        flow.take("")
        #expect(flow.problem == "Copy the link your other device shows, then paste it.")
        flow.take("hello")
        #expect(flow.problem?.hasPrefix("That is not a herder link.") == true)
        // A machine's code is not your other device's: it would make you a second person.
        flow.take(Self.own)
        #expect(flow.step == .code && flow.request == nil)
        #expect(flow.problem?.hasPrefix("That code is a machine’s.") == true)

        flow.take("Open this link:\n\(Self.shared)\n")
        #expect(flow.step == .signIn && flow.problem == nil && flow.progress == nil)
        #expect(flow.shared?.person.name == "alice")
        #expect(!flow.yieldsToAMachine, "the first machine signed in ends Welcome before the rest")
        flow.back()
        #expect(flow.step == .choice && flow.shared == nil)
    }

    /// The link a device nearby sends signs in as a scanned one does.
    @Test func aDeviceNearbySendsYourMachinesToSignInTo() async throws {
        let flow = WelcomeFlow()
        flow.findNearby()
        let pair = NearbyTests.Pair()
        let join = NearbyJoin(transport: pair.mac, name: "Studio Mac") { flow.signIn($0) }
        pair.approval.start()
        join.start()
        pair.air.connect(pair.phone, pair.mac)
        pair.air.flush()
        await pair.approval.approve()
        pair.air.flush()
        #expect(flow.step == .signIn)
        #expect(flow.shared == NearbyTests.link)
    }

    @Test func approvingMakesAPasskeyUnderTheNameGivenThenIsDone() async {
        let flow = WelcomeFlow(name: "Tomas ")
        flow.step = .machine
        flow.take(Self.own)
        var asked: [String] = []
        await flow.approve { request, name in
            #expect(request.fingerprint == Self.fingerprint)
            asked.append(name)
            return "trash-can-host"
        }
        #expect(asked == ["Tomas"])
        #expect(flow.step == .done && flow.progress == 3)
        #expect(flow.machine == "trash-can-host")
        #expect(!flow.approving)
    }

    @Test func closingThePasskeyPromptStaysToTryAgainButAFailureSaysWhy() async {
        let flow = WelcomeFlow(name: "Tomas")
        flow.step = .machine
        flow.take(Self.own)
        await flow.approve { _, _ in throw ASAuthorizationError(.canceled) }
        #expect(flow.step == .approve && flow.problem == nil)
        await flow.approve { _, _ in throw HerderError.Local(detail: "the code has expired") }
        #expect(flow.step == .approve)
        #expect(flow.problem?.contains("the code has expired") == true)
    }

    @Test func aMachineAddedAnotherWayEndsWelcomeOnlyOffTheNewPathsLastSteps() {
        let flow = WelcomeFlow(name: "Tomas")
        #expect(flow.yieldsToAMachine)
        flow.step = .name
        #expect(flow.yieldsToAMachine)
        flow.step = .approve
        #expect(!flow.yieldsToAMachine)
        flow.step = .done
        #expect(!flow.yieldsToAMachine)
        flow.step = .nearby
        #expect(flow.yieldsToAMachine)
    }

    /// On a Mac, Welcome first asks what it is for: running agents here goes to its install;
    /// using your machines from here to today's choices; Back asks again.
    @Test func aMacAsksWhatItIsForAndRoutesEachWay() {
        #expect(WelcomeFlow(name: "Tomas").step == .choice, "an iPhone asks nothing first")
        let flow = WelcomeFlow(name: "Tomas", asksPurpose: true)
        #expect(flow.step == .purpose && flow.progress == nil)
        flow.runHere()
        #expect(flow.step == .runHere && flow.progress == nil)
        #expect(flow.yieldsToAMachine, "this Mac signed in ends Welcome")
        flow.back()
        #expect(flow.step == .purpose)
        flow.useMachines()
        #expect(flow.step == .choice)
        flow.findNearby()
        flow.back()
        #expect(flow.step == .choice)
        flow.back()
        #expect(flow.step == .purpose)
    }

    /// `herder service install` opens this Mac's own link in the app: Welcome takes it on Run
    /// agents here, or still asking what the Mac is for, and nowhere else.
    @Test func runAgentsHereTakesThisMacsOwnLink() throws {
        let request = try #require(ApprovalRequest(url: try #require(URL(string: Self.own))))
        let flow = WelcomeFlow(name: "Tomas", asksPurpose: true)
        #expect(flow.takeHere(request))
        #expect(flow.step == .runHere && flow.here == request)
        flow.back()
        #expect(flow.here == nil)

        flow.runHere()
        flow.take("")
        #expect(flow.problem == "Copy the herder://own link Terminal shows, then paste it.")
        flow.take(Self.own.replacingOccurrences(of: "herder://own", with: "herder://login"))
        #expect(flow.problem?.hasPrefix("That link signs something else in.") == true)
        flow.take(Self.shared)
        #expect(flow.step == .runHere && flow.shared == nil, "another device's link signs nothing in here")
        flow.take("Open this link:\n\(Self.own)\n")
        #expect(flow.here == request && flow.problem == nil)

        // Elsewhere an opened link goes to its own sheet.
        flow.back()
        flow.useMachines()
        #expect(!flow.takeHere(request) && flow.here == nil)
        #expect(!WelcomeFlow(name: "Tomas").takeHere(request), "an iPhone runs no agents")
    }

    @Test func eachWayToInstallSaysWhatToRun() {
        #expect(WelcomeFlow.Install.linuxOrMac.command == "curl -fsSL https://herder.sh/install | sh\nherder service install")
        #expect(WelcomeFlow.Install.hasHerder.command == "herder claim")
        #expect(WelcomeFlow.Install.container.command.hasSuffix("herder claim"))
    }
}
