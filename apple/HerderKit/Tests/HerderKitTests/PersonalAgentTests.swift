#if os(macOS)
import AppKit
#endif
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// The person `p1`'s agent `01A` with its helper `01B`, and their own session `01C` with a
/// summary, all on `box`.
private func agentMachine(person: PersonId? = "p1") -> Machine {
    var box = machine("box", name: "box", sessions: ["01A", "01B", "01C"], personId: person)
    box.sessions[0].chat = true
    box.sessions[0].personalAgent = "p1"
    box.sessions[0].summary = "Runs your work."
    box.sessions[1].parent = "01A"
    box.sessions[2].summary = "Adds a dark theme."
    return box
}

/// The machines a test's `AlwaysOnMachines` asked.
@MainActor final class AskedHosts {
    var hosts: [HostId] = []
}

@MainActor struct PersonalAgentTests {
    @Test func theAgentIsPinnedAndItsHelpersLeaveTheLists() {
        let lists = Lists(machines: [agentMachine()], sessions: [:])
        #expect(lists.agent?.key == SessionKey(hostId: "box", sessionId: "01A"))
        #expect(lists.agent?.summary == "Runs your work.")
        let listed = (lists.chats + lists.projects.flatMap(\.sessions)).map(\.key.sessionId)
        #expect(!listed.contains("01A"))
        #expect(!listed.contains("01B"))
        #expect(listed.contains("01C"))
        #expect(lists.projects.flatMap(\.sessions).first { $0.key.sessionId == "01C" }?.summary == "Adds a dark theme.")
    }

    @Test func anotherPersonsAgentIsAnOrdinaryChat() {
        let lists = Lists(machines: [agentMachine(person: "p2")], sessions: [:])
        #expect(lists.agent == nil)
        #expect(lists.chats.map(\.key.sessionId).contains("01A"))
    }

    @Test func theRowSaysWhyNoAgentRunsElseWhatItIsAbout() {
        let lists = Lists(machines: [agentMachine()], sessions: [:])
        #expect(PersonalAgentText.line(agent: lists.agent, waiting: nil) == "Runs your work.")
        #expect(PersonalAgentText.line(agent: nil, waiting: "no online machine runs hub work")
            == "Waiting: no online machine runs hub work")
    }

    /// The agent goes by the hub's name for it, else the title its machine lists, and never by
    /// the title written from its conversation: in its row, header, requests and search.
    @Test func theAgentGoesByItsNameEverywhere() {
        var head = agentMachine().sessions[0]
        head.title = "Juniper"
        #expect(PersonalAgentText.title(name: "Robin", head: head) == "Robin")
        #expect(PersonalAgentText.title(name: nil, head: head) == "Juniper")
        #expect(PersonalAgentText.title(name: "", head: head) == "Juniper")
        head.title = nil
        #expect(PersonalAgentText.title(name: nil, head: head) == "Your agent")
        #expect(PersonalAgentText.title(name: nil, head: nil) == "Your agent")

        var script = Script("01A", host: "box"), other = Script("01C", host: "box")
        let titled = EventBody.titleChanged(title: "Fix the padding", source: .auto)
        let sessions = [
            script.key: script.model([AgentScript.created, titled] + AgentScript.turn("t1", [AgentScript.note("t1")], [
                .questionAsked(questionId: "q", turnId: "t1", text: "Merge it?", choices: [], multiSelect: false,
                               routedTo: .user, reason: nil)], ends: false)),
            other.key: other.model([created(), titled]),
        ]
        let lists = Lists(machines: [agentMachine()], sessions: sessions, agentName: "Juniper")
        #expect(lists.agent?.title == "Juniper")
        let request = lists.requests.first { $0.session.key == script.key }
        #expect(request.map { RequestAlerts.content(of: $0).title } == "Juniper asks you")
        #expect(request?.session.matches("juniper") == true)
        #expect(request?.session.matches("padding") == false)
        #expect(lists.projects.flatMap(\.sessions).first { $0.key == other.key }?.title == "Fix the padding")
        #expect(AgentMark.initial("juniper") == "J")
        #expect(AgentMark.initial("7 of nine") == "O")
        #expect(AgentMark.initial("7") == "7")
    }

    /// The row keeps its place while its hub is away, under the title the machine lists: the
    /// hub's name for the agent goes with its connection, and comes back with it.
    @Test func theRowStaysWhileItsHubIsAway() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        #expect(!PersonalAgentRow.shows(fleet))
        var hub = agentMachine()
        hub.hosts = [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "")]
        hub.sessions[0].title = "Juniper"
        hub.connection = .disconnected(error: "gone")
        fleet.setMachinesForTesting([hub])
        #expect(fleet.agentHub == nil)
        #expect(PersonalAgentRow.shows(fleet))
        #expect(PersonalAgentRow.shows(fleet, query: "juni"))
        #expect(PersonalAgentRow.shows(fleet, query: "juniper "))
        #expect(!PersonalAgentRow.shows(fleet, query: "padding"))
        #expect(fleet.agentName == "Juniper")
        hub.sessions.removeFirst()
        fleet.setMachinesForTesting([hub])
        #expect(!PersonalAgentRow.shows(fleet))
    }

    /// A rename on another device reaches this one as the title of the agent's session: the hub
    /// is asked for the name again then, and not by anything else that changes in the lists.
    @Test func aRenameElsewhereAsksForTheNameAgain() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        var hub = agentMachine()
        hub.hosts = [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "")]
        hub.sessions[0].title = "Juniper"
        fleet.setMachinesForTesting([hub])
        let first = try #require(fleet.personalAgentAsked)
        // What the hub answered names the agent in the lists, whatever its machine lists.
        fleet.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "")
        hub.sessions[0].summary = "Something else."
        hub.sessions[2].title = "Another session"
        fleet.setMachinesForTesting([hub])
        #expect(fleet.personalAgentAsked == first)
        hub.sessions[0].title = "Robin"
        fleet.setMachinesForTesting([hub])
        #expect(fleet.lists.agent?.title == "Juniper")
        let second = try #require(fleet.personalAgentAsked)
        #expect(second != first)
        fleet.setMachinesForTesting([hub])
        #expect(fleet.personalAgentAsked == second)
    }

    /// The agent's chat leaves its machine to the inspector, reached through the hub's copy or
    /// its own; every other session names it, another person's agent too.
    @Test func onlyTheAgentsChatLeavesOutItsMachine() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let own = SessionKey(hostId: "box", sessionId: "01A"), copy = SessionKey(hostId: "h-hub", sessionId: "01A")
        var hub = machine("h-hub", name: "home-hub", sessions: ["01A"], personId: "p1")
        hub.sessions[0].hostId = "box"
        hub.sessions[0].personalAgent = "p1"
        fleet.setMachinesForTesting([agentMachine(), hub])
        #expect(!fleet.namesMachine(of: own))
        #expect(!fleet.namesMachine(of: copy))
        #expect(fleet.namesMachine(of: SessionKey(hostId: "box", sessionId: "01C")))
        fleet.setMachinesForTesting([agentMachine(person: "p2")])
        #expect(fleet.namesMachine(of: own))
    }

    /// The row's mark carries a state only when the person has to act.
    @Test func theRowsMarkSaysOnlyWhatNeedsThePerson() {
        let shown = [SessionState.running, .waiting, .needsYou, .idle, .done, .error, .archived, .moved]
            .filter { PersonalAgentText.attention($0) != nil }
        #expect(shown == [.needsYou, .error])
    }

    /// The header says a turn runs only when its chat shows it, or the person waits behind it.
    @Test func theHeaderIsQuietDuringAQuietTurn() {
        var script = Script()
        var model = script.model([AgentScript.created] + AgentScript.turn("t1", [AgentScript.note("t1")],
                                                                         AgentScript.runs("t1"), ends: false))
        let mine = [QueuedPrompt(promptId: "1", text: "Mine", images: 0, by: nil, agentMessage: nil)]
        let note = [QueuedPrompt(promptId: "2", text: "[herder] Note", images: 0, by: nil, agentMessage: AgentScript.message)]
        #expect(model.agentState([], activity: false) == nil)
        #expect(model.agentState(note, activity: false) == nil)
        #expect(model.agentState(mine, activity: false) == .running)
        #expect(model.agentState([], activity: true) == .running)
        for body in [EventBody.turnCompleted(turnId: "t1", usage: nil), .sessionStatusChanged(status: .idle, retryAt: nil)] {
            model.apply(script.event(body))
        }
        #expect(model.agentState(mine, activity: true) == nil)
        for body in AgentScript.turn("t2", [AgentScript.asks("t2", "Go on.")], [], ends: false) { model.apply(script.event(body)) }
        #expect(model.agentState([], activity: false) == .running)
        model.apply(script.event(.sessionStatusChanged(status: .needsLogin, retryAt: nil)))
        #expect(model.agentState([], activity: false) == .needsYou)
        #expect(model.stateLabel == "Needs sign-in")
        #expect(PersonalAgentText.place(state: nil, compact: true) == "Your agent · All machines")
        #expect(PersonalAgentText.place(state: "Running", compact: true) == "All machines")
        #expect(PersonalAgentText.place(state: "Running", compact: false) == "Your agent · All machines")
    }

    @Test func aBlankNameGoesBackToTheHubsDefault() {
        #expect(PersonalAgentText.name("  ") == nil)
        #expect(PersonalAgentText.name(" Juniper ") == "Juniper")
    }

    @Test func integrationsSaysHowThePersonalAgentStands() {
        let hub = machine("h-hub", name: "home-hub", sessions: [], personId: "p1")
        #expect(IntegrationStatus.personalAgent(hub: nil, agent: nil).text == "Needs a hub")
        #expect(IntegrationStatus.personalAgent(hub: hub, agent: nil).text == "")
        let off = IntegrationStatus.personalAgent(hub: hub, agent: PersonalAgent(name: "Collie", named: false,
                                                                                 defaultName: "Collie", prompt: ""))
        #expect(off.text == "Off" && off.setUp)
        let on = PersonalAgent(enabled: true, name: "Collie", named: false, defaultName: "Collie", prompt: "")
        #expect(IntegrationStatus.personalAgent(hub: hub, agent: on) == IntegrationStatus(text: "On", tone: .success))
        var waiting = on
        waiting.waiting = "no machine marked 24/7 that has you on it is online"
        #expect(IntegrationStatus.personalAgent(hub: hub, agent: waiting).text == "On · waiting")
    }

    /// Only the hub's machines this device owns and is connected to are asked, and those marked
    /// are listed.
    @Test func the247MachinesAreAskedOfTheirOwners() async {
        let hub = machine("h-hub", name: "home-hub", sessions: [],
                          hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: ""),
                                  FleetHost(hostId: "laptop", hostName: "laptop", online: true, lastSeen: ""),
                                  FleetHost(hostId: "theirs", hostName: "theirs", online: true, lastSeen: "")],
                          personId: "p1")
        let mine = [machine("box", name: "box", sessions: []), machine("laptop", name: "laptop", sessions: []),
                    machine("theirs", name: "theirs", sessions: [], role: .member),
                    machine("elsewhere", name: "elsewhere", sessions: [])]
        let askable = AlwaysOnMachines.askable(hub, in: mine + [hub]).map(\.hostId)
        #expect(askable == ["box", "laptop"])
        let asked = AskedHosts()
        let machines = AlwaysOnMachines { host in
            asked.hosts.append(host)
            return .hubWork(settings: HubWorkSettings(maxPermission: .fullAccess, alwaysOn: host == "box"))
        }
        await machines.reload(askable)
        #expect(asked.hosts == ["box", "laptop"])
        #expect(machines.asked)
        #expect(machines.marked == ["box": true, "laptop": false])
    }

    #if os(macOS)
    /// The Board with the agent pinned over a session and its summary, a helper card, and the
    /// hub's Personal agent as an owner, at the Mac's width and the iPhone's, in light and
    /// dark; with `HERDER_SCREENSHOT_DIR` set, written there as `personal-agent-<what>-<device>-<scheme>.png`.
    @Test func drawsThePersonalAgent() async throws {
        for (device, width, height) in [("mac", 760.0, 420.0), ("iphone", 393.0, 520.0)] {
            for scheme in [ColorScheme.dark, .light] {
                guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
                    throw CancellationError()
                }
                var hub = agentMachine()
                hub.hosts = [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "")]
                hub.sessions[1].title = "Fix the settings padding"
                hub.sessions[1].projectId = "github.com/acme/app"
                hub.sessions[1].summary = "Fixes the settings page's padding on narrow windows."
                hub.sessions[2].title = "Dark theme for settings"
                hub.sessions[2].projectId = "github.com/acme/app"
                fleet.setMachinesForTesting([hub])
                fleet.personalAgent = PersonalAgent(
                    enabled: true, name: "Juniper", named: true, defaultName: "Collie",
                    prompt: "Merge once CI is green. Ask me before anything touches billing.")
                let tag = "\(device)-\(scheme == .dark ? "dark" : "light")"
                try await shoot(BoardView(fleet: fleet, selection: nil), width: width, height: height, scheme: scheme,
                                named: "personal-agent-board-\(tag)")
                let card = HelperCard(child: ChildRef(sessionId: "01B", task: "Fix the settings padding"), fleet: fleet,
                                      parent: SessionKey(hostId: "box", sessionId: "01A"), open: { _ in })
                    .padding(16)
                try await shoot(card, width: width, height: 200, scheme: scheme, named: "personal-agent-helper-\(tag)")
                try await shoot(PersonalAgentSection(fleet: fleet).padding(16), width: width,
                                height: 200, scheme: scheme, named: "personal-agent-settings-\(tag)")
                // The integration's page, as an owner of home-hub, with box marked 24/7 and the
                // agent waiting.
                let pageHub = machine("h-hub", name: "home-hub", sessions: [],
                                      hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: ""),
                                              FleetHost(hostId: "laptop", hostName: "laptop", online: false, lastSeen: "")],
                                      personId: "p1")
                fleet.setMachinesForTesting([pageHub, machine("box", name: "box", sessions: []),
                                             machine("laptop", name: "laptop", sessions: [])])
                fleet.personalAgent?.waiting = "no machine marked 24/7 that has you on it is online: an owner marks one 24/7 on its page in the herder app"
                let alwaysOn = AlwaysOnMachines { host in
                    .hubWork(settings: HubWorkSettings(maxPermission: .fullAccess, alwaysOn: host == "box"))
                }
                await alwaysOn.reload(["box", "laptop"])
                try await shoot(PersonalAgentPage(fleet: fleet, alwaysOn: alwaysOn), width: width,
                                height: 900, scheme: scheme, named: "personal-agent-integration-\(tag)")
            }
        }
    }

    private func shoot(_ content: some View, width: CGFloat, height: CGFloat, scheme: ColorScheme,
                       named name: String) async throws {
        let root = content.frame(width: width, height: height, alignment: .topLeading)
            .layer(.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.touchLayout, width < 500)
            .environment(\.forcedColorScheme, nil)
        let host = NSHostingView(rootView: root)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "\(name).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
    #endif
}
