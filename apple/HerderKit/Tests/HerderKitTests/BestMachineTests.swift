import Foundation
import Herder
@testable import HerderKit
import Testing
#if os(macOS)
import AppKit
import SwiftUI
#endif

/// Best machine in a project's draft (P39.2): the hub that places it, a request of yours still
/// waiting, what the draft says at each state, and the draft as it waits.
@MainActor struct BestMachineTests {
    static func placement(_ state: PlacementState, person: PersonId = "p1") -> Placement {
        Placement(placementId: "pl1", personId: person, projectId: "p-api", provider: "claude", needs: [],
                  requestedAt: "2026-12-21T10:00:00Z", state: state)
    }

    /// box with the api project and a Claude account, and home-hub over it, which `placements`.
    static func machines(placements: [Placement] = [], hubConnected: Bool = true) -> [Machine] {
        let api = Project(projectId: "p-api", name: "api", paths: [], defaultPermissionMode: nil, defaultAccount: nil,
                          setupCommand: nil)
        let account = Account(accountId: "main", provider: "claude", label: "Main", configDir: nil, email: nil, usage: [])
        var hub = machine("h-hub", name: "home-hub", sessions: [],
                          hosts: [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "2026-12-21T10:00:00Z")],
                          personId: "p1", connection: hubConnected ? .connected : .connecting)
        hub.placements = placements
        return [machine("box", name: "box", sessions: [], projects: [api], accounts: [account]), hub]
    }

    @Test func theConnectedHubPlacesIt() {
        #expect(BestMachine.hub(in: Self.machines())?.hostId == "h-hub")
        #expect(BestMachine.hub(in: Self.machines(hubConnected: false)) == nil)
        // The menu says it goes to the 24/7 machines.
        #expect(BestMachine.detail.contains("24/7"))
    }

    @Test func onlyYourOwnRequestsNotPlacedYetArePending() {
        let waiting = Self.placement(.waiting(reason: .notCloned, message: "no online machine has api cloned"))
        #expect(BestMachine.pending(in: Self.machines(placements: [waiting])) == [waiting])
        let theirs = Self.placement(.waiting(reason: .noRoom, message: "full"), person: "p2")
        let placed = Self.placement(.placed(hostId: "box", sessionId: "s1"))
        #expect(BestMachine.pending(in: Self.machines(placements: [theirs, placed])).isEmpty)
    }

    /// Each request has a row that opens the draft it was sent from, so it takes over no other
    /// draft of the project; one from another of your devices has a draft that follows it.
    @Test func eachRequestIsAwaitedByItsOwnDraft() throws {
        hold(as: "pl2")
        let elsewhere = Self.placement(.waiting(reason: .notCloned, message: "no online machine has api cloned"))
        var sent = elsewhere
        sent.placementId = "pl2"
        let awaited = try fleet(placements: [elsewhere, sent]).awaited(in: drafts)
        #expect(awaited.map(\.placement) == [sent, elsewhere])
        #expect(awaited.first?.draft == draft)
        #expect(awaited.first?.prompt == "fix it")
        let following = try #require(awaited.last?.draft)
        #expect(following.projectId == "p-api" && following.key != draft.key)
        #expect(BestMachine.followed(by: following) == elsewhere.placementId)
        #expect(BestMachine.followed(by: draft) == nil)
        // Its hub away, one sent from here still shows, with nothing known of it.
        let away = try fleet(placements: []).awaited(in: drafts)
        #expect(away.map(\.draft) == [draft] && away.first?.placement == nil)
    }

    @Test func theDraftSaysWhyItWaitsThenWhereItStartsThenOpensTheSession() {
        let machines = Self.machines()
        let asking = BestMachine.status(of: nil, in: machines)
        #expect(asking.text == "Finding the best machine…" && !asking.waiting)
        let waiting = Self.placement(.waiting(reason: .notCloned, message: "no online machine has api cloned"))
        let waits = BestMachine.status(of: waiting, in: machines)
        #expect(waits.text == "Waiting: no online machine has api cloned" && waits.waiting)
        let starting = BestMachine.status(of: Self.placement(.starting(hostId: "box")), in: machines)
        #expect(starting.text == "Starting a session on box…" && !starting.waiting)
        // A machine this device is not paired with goes by the name its hub lists.
        #expect(BestMachine.name(of: "box", in: [machines[1]]) == "box")
        let placed = Self.placement(.placed(hostId: "box", sessionId: "s1"))
        #expect(BestMachine.latest(waiting, in: Self.machines(placements: [placed])) == placed)
        #expect(BestMachine.session(of: placed, in: machines) == SessionKey(hostId: "box", sessionId: "s1"))
        // On a machine this device is not paired with, it opens through the hub.
        #expect(BestMachine.session(of: placed, in: [machines[1]]) == SessionKey(hostId: "h-hub", sessionId: "s1"))
        #expect(BestMachine.session(of: waiting, in: machines) == nil)
    }

    @Test func onlyANewerHubIsSentImagesAndFiles() {
        var hub = Self.machines()[1]
        #expect(!BestMachine.takesAttachments(hub))
        for (version, takes) in [("0.31.1", false), ("0.32.0", false), ("0.32.1", true), ("0.33.0", true), ("1.0.0", true)] {
            hub.herderVersion = version
            #expect(BestMachine.takesAttachments(hub) == takes, "\(version)")
        }
    }

    /// A draft of the api project, and drafts that hold what it was sent with.
    private let draft = Draft(hostId: "box", projectId: "p-api")
    private let image = Herder.Image(mediaType: "image/png", data: Data([1, 2, 3]))
    private let drafts = PromptDrafts(directory: FileManager.default.temporaryDirectory
        .appendingPathComponent("drafts-\(UUID().uuidString)", isDirectory: true))

    private func fleet(placements: [Placement]) throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(Self.machines(placements: placements))
        return fleet
    }

    private func hold(as placement: PlacementId?, for hub: HostId = "h-hub") {
        let id = drafts.hold(.init(text: "fix it", images: [image]), from: draft, for: hub)
        if let placement { drafts.took(placement, for: id) }
    }

    @Test func aRequestIsHeldWhileItWaitsAndDoneWithOncePlaced() throws {
        hold(as: "pl1")
        let waiting = Self.placement(.waiting(reason: .noRoom, message: "full"))
        let fleet = try fleet(placements: [waiting])
        fleet.settlePlacements(in: drafts)
        fleet.settle("pl1", listed: [waiting], in: drafts)
        #expect(drafts.request(of: "pl1") != nil)
        fleet.setMachinesForTesting(Self.machines(placements: [Self.placement(.placed(hostId: "box", sessionId: "s1"))]))
        fleet.settlePlacements(in: drafts)
        #expect(drafts.requests.isEmpty)
        #expect(drafts.load(draft.key) == nil)
        #expect(fleet.toast == nil)
    }

    @Test func aRequestItsHubForgotGoesBackInItsDraft() throws {
        hold(as: "pl1")
        let fleet = try fleet(placements: [])
        // Not on the machines' lists alone: a hub just connected has not sent its own yet.
        fleet.settlePlacements(in: drafts)
        #expect(drafts.request(of: "pl1") != nil)
        fleet.settle("pl1", listed: [], in: drafts)
        #expect(drafts.load(draft.key)?.text == "fix it")
        #expect(drafts.load(draft.key)?.herderImages == [image])
        #expect(fleet.toast?.text == "Your message is back in its draft")
    }

    @Test func aRequestTheAppQuitOnOrWhoseHubIsGoneGoesBackInItsDraft() throws {
        let fleet = try fleet(placements: [])
        for (placement, hub) in [(nil, "h-hub"), ("pl1", "h-gone")] as [(PlacementId?, HostId)] {
            hold(as: placement, for: hub)
            fleet.settlePlacements(in: drafts)
            #expect(drafts.requests.isEmpty)
            #expect(drafts.load(draft.key)?.text == "fix it")
            drafts.save(.init(text: "", images: []), for: draft.key)
        }
    }

    @Test func aRequestTheHubNeverGotGoesBackInItsDraft() async throws {
        let fleet = try fleet(placements: [])
        drafts.save(.init(text: "And another thing.", images: [], draft: draft), for: draft.key)
        let spec = PlacementSpec(projectId: "p-api", provider: "claude", model: nil, permissionMode: .ask, needs: [],
                                 prompt: "fix it", images: [image], files: [])
        // No profile knows this hub, so the client refuses to send to it.
        let request = fleet.place(spec, from: draft, on: "h-hub", drafts: drafts)
        let sending = try #require(fleet.placing(from: draft.key, drafts: drafts))
        // One row for it, also while the hub lists it before its answer says which it is.
        let listed = Self.placement(.waiting(reason: .noRoom, message: "full"))
        fleet.setMachinesForTesting(Self.machines(placements: [listed]))
        #expect(fleet.awaited(in: drafts).map(\.draft) == [draft])
        #expect(drafts.held(sending.id)?.herderImages == [image])
        // Still on its way, so nothing settles it.
        fleet.settlePlacements(in: drafts)
        #expect(drafts.holdsAny(from: draft.key))
        guard case .failure = await request.value else {
            Issue.record("a hub no profile knows took the request")
            return
        }
        #expect(fleet.placing.isEmpty)
        #expect(drafts.requests.isEmpty)
        #expect(drafts.load(draft.key)?.text == "fix it\n\nAnd another thing.")
        #expect(drafts.load(draft.key)?.herderImages == [image])
        #expect(fleet.toast?.failed == true)
    }

    #if os(macOS)
    /// The draft with a request of yours waiting on Best machine, with why and Cancel, at the
    /// Mac's width and the iPhone's, in light and dark; with `HERDER_SCREENSHOT_DIR` set, written
    /// there as `best-machine-waiting-<device>-<scheme>.png`.
    @Test func drawsTheDraftWaitingForTheBestMachine() async throws {
        let waiting = Self.placement(.waiting(reason: .notCloned, message: "no online machine has api cloned"))
        for (device, width, height) in [("mac", 900.0, 640.0), ("iphone", 393.0, 760.0)] {
            for scheme in [ColorScheme.dark, .light] {
                guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
                    throw CancellationError()
                }
                fleet.setMachinesForTesting(Self.machines(placements: [waiting]))
                let draft = DraftSessionView(fleet: fleet, draft: BestMachine.draft(following: waiting, on: "box"),
                                             created: { _ in }, moved: { _ in }, drafts: drafts)
                try await shoot(draft, width: width, height: height, scheme: scheme,
                                named: "best-machine-waiting-\(device)")
            }
        }
    }

    /// A project's draft with a hub connected, on Best machine before anything is picked; with
    /// `HERDER_SCREENSHOT_DIR` set, written there as `best-machine-default-<device>-<scheme>.png`.
    @Test func drawsTheDraftOnTheBestMachineByDefault() async throws {
        for (device, width, height) in [("mac", 900.0, 640.0), ("iphone", 393.0, 760.0)] {
            for scheme in [ColorScheme.dark, .light] {
                guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
                    throw CancellationError()
                }
                fleet.setMachinesForTesting(Self.machines())
                let draft = DraftSessionView(fleet: fleet, draft: Draft(hostId: "box", projectId: "p-api"),
                                             created: { _ in }, moved: { _ in })
                try await shoot(draft, width: width, height: height, scheme: scheme,
                                named: "best-machine-default-\(device)")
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
        let file = "\(name)-\(scheme == .dark ? "dark" : "light").png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
    #endif
}
