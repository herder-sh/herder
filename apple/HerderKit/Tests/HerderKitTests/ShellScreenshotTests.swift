#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the frame every screen sits in, in light and dark: the Mac window with the sidebar open
/// on Sessions, with the rail on a project and no session open, the window narrow enough that
/// the list takes the whole pane, and Sessions at an iPhone's width; then long names and titles
/// beside the sidebar and at an iPhone's width, which must cut off rather than wrap or push. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `shell-<view>-<appearance>.png`.
@MainActor @Suite(.serialized) struct ShellScreenshotTests {
    @Test(arguments: ["light", "dark"])
    func drawsTheBoardBesideTheSidebar(appearance: String) async throws {
        let fleet = try await sampleFleet()
        try await shoot(window(fleet, item: .board), collapsed: false, size: CGSize(width: 1440, height: 760),
                        appearance: appearance, named: "shell-board-sidebar")
    }

    @Test(arguments: ["light", "dark"])
    func drawsAProjectBesideTheRail(appearance: String) async throws {
        let fleet = try await sampleFleet()
        try await shoot(window(fleet, item: .project("github.com/acme/api")), collapsed: true,
                        size: CGSize(width: 1280, height: 640), appearance: appearance, named: "shell-project-rail")
    }

    @Test(arguments: ["light", "dark"])
    func drawsTheBoardInANarrowWindow(appearance: String) async throws {
        let fleet = try await sampleFleet()
        try await shoot(window(fleet, item: .board), collapsed: true, size: CGSize(width: 760, height: 640),
                        appearance: appearance, named: "shell-board-narrow")
    }

    @Test(arguments: ["light", "dark"])
    func drawsTheBoardAtTheIPhonesWidth(appearance: String) async throws {
        let fleet = try await sampleFleet()
        try await shoot(NavigationStack { BoardView(fleet: fleet, query: "").background(.ground) }, collapsed: true,
                        size: CGSize(width: 393, height: 640), appearance: appearance, named: "shell-board-iphone")
    }

    @Test(arguments: ["light", "dark"])
    func drawsLongNamesBesideTheSidebar(appearance: String) async throws {
        let fleet = try await sampleFleet(long: true)
        try await shoot(window(fleet, item: .board), collapsed: false, size: CGSize(width: 1100, height: 640),
                        appearance: appearance, named: "shell-long-sidebar")
    }

    @Test(arguments: ["light", "dark"])
    func drawsLongNamesAtTheIPhonesWidth(appearance: String) async throws {
        let fleet = try await sampleFleet(long: true)
        try await shoot(NavigationStack { BoardView(fleet: fleet, query: "").background(.ground) }, collapsed: true,
                        size: CGSize(width: 393, height: 640), appearance: appearance, named: "shell-long-iphone")
    }

    @Test(arguments: ["light", "dark"])
    func drawsAnEmptyBoard(appearance: String) async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting([machine("studio", name: "studio", sessions: [])])
        try await Task.sleep(for: .milliseconds(300))
        try await shoot(window(fleet, item: .board), collapsed: false, size: CGSize(width: 1280, height: 560),
                        appearance: appearance, named: "shell-board-empty")
    }

    private func window(_ fleet: Fleet, item: SidebarItem) -> some View {
        DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(item), pages: .constant(PageStack()),
                     session: .constant(nil), draft: .constant(nil), people: FleetPeople(fleet: fleet), opened: { _ in },
                     perform: { _ in })
    }

    private func shoot(_ view: some View, collapsed: Bool, size: CGSize, appearance: String,
                       named name: String) async throws {
        // A store of its own: other suites set the sidebar's key in the standard one as they run.
        let suite = "shell-screenshots-\(UUID().uuidString)"
        let store = try #require(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        store.set(collapsed, forKey: "sidebarCollapsed")
        let dark = appearance == "dark"
        let host = NSHostingView(rootView: view.defaultAppStorage(store)
            .environment(\.colorScheme, dark ? .dark : .light))
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "\(name)-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }

    /// studio with three projects' tasks, one waiting on an approval, and a chat; with `long`, a
    /// fourth project and tasks whose names run far past any row.
    private func sampleFleet(long: Bool = false) async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let api = "github.com/acme/api"
        let web = "github.com/acme/web"
        let docs = "github.com/acme/docs"
        let ledger = "github.com/acme/payments-reconciliation-and-ledger-migration-service"
        let projects = long ? [api, web, docs, ledger] : [api, web, docs]
        // Title, project (`nil` for a chat), and whether it waits on an approval.
        let stress: [(String, String?, Bool)] = !long ? [] : [
            ("Move every invoice from the old billing tables onto the ledger without losing a cent", ledger, true),
            ("Why does the reconciliation job report a mismatch every first Monday of the month?", nil, false),
        ]
        let sessions: [(String, String?, Bool)] = stress + [
            ("Audit webhook retries", api, false),
            ("Upgrade date-fns to v4", web, true),
            ("Move invoices onto the ledger", api, false),
            ("Rate-limit the public API per key", api, false),
            ("Fix the flaky checkout e2e test", web, false),
            ("Document the billing webhooks", docs, false),
            ("What is a monad?", nil, false),
        ]
        let ids = sessions.indices.map { String(format: "01K%023d", $0) }
        var studio = machine("studio", name: "studio", sessions: ids, projects: projects.map {
            Project(projectId: $0, name: String($0.split(separator: "/").last ?? ""), paths: [],
                    defaultPermissionMode: nil, defaultAccount: nil, setupCommand: nil)
        })
        for (index, session) in sessions.enumerated() {
            studio.sessions[index].projectId = session.1
            studio.sessions[index].chat = session.1 == nil
        }
        fleet.setMachinesForTesting([studio])
        for (index, session) in sessions.enumerated() {
            var script = Script(ids[index], host: "studio")
            var events = [script.event(created()), script.event(.titleChanged(title: session.0, source: .auto))]
            if session.2 {
                events.append(script.event(.approvalRequested(approvalId: "a", turnId: "t", toolCallId: "i",
                                                              summary: "Run npm install", routedTo: .user, reason: nil,
                                                              secret: nil, secretRequest: nil)))
            }
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        return fleet
    }
}
#endif
