#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the hub's pending asks (docs/specs/asks.md, "Where the asks show") in light and dark:
/// the Mac's Tasks board and the iPhone's Needs you with an approval and questions answered in
/// place, a project's view on the Mac and the iPhone with its sessions' asks on top, and the
/// agent's line naming the oldest. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes
/// them there as `asks-<screen>-<appearance>.png`.
@MainActor @Suite(.serialized) struct AsksScreenshotTests {
    nonisolated static let appearances = ["light", "dark"]

    @Test(arguments: appearances) func drawsTheMacsBoard(appearance: String) async throws {
        let (fleet, model) = try await sample()
        let board = TasksView(fleet: fleet, only: TaskFixtures.web, model: model)
        let pane = Pane(fleet: fleet, title: "Tasks", status: TasksView.status(fleet, model: model)) { board } actions: { EmptyView() }
            .background(.ground)
        try await shoot(pane, size: CGSize(width: 1440, height: 900), named: "asks-tasks-mac-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsTheIPhonesNeedsYou(appearance: String) async throws {
        let (fleet, model) = try await sample()
        let needs = TasksNeedsYouPage(fleet: fleet, model: model, projectId: nil).environment(\.touchLayout, true)
        try await shoot(needs, size: CGSize(width: 393, height: 852), named: "asks-tasks-iphone-needs-you-\(appearance).png", appearance)
        let board = TasksView(fleet: fleet, only: TaskFixtures.web, model: model, phone: true, stage: .working)
            .environment(\.touchLayout, true)
        try await shoot(board, size: CGSize(width: 393, height: 852), named: "asks-tasks-iphone-board-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsTheProjectsView(appearance: String) async throws {
        let (fleet, _) = try await sample()
        let store = try #require(UserDefaults(suiteName: "asks-screenshots-\(UUID().uuidString)"))
        store.set(true, forKey: "sidebarCollapsed")
        let shell = DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(.project(TaskFixtures.web)),
                                 pages: .constant(PageStack()), session: .constant(nil), draft: .constant(nil),
                                 people: FleetPeople(fleet: fleet), opened: { _ in }, perform: { _ in },
                                 drafts: PromptDrafts(directory: temporaryProfile()))
            .defaultAppStorage(store)
        try await shoot(shell, size: CGSize(width: 1280, height: 640), named: "asks-project-mac-\(appearance).png", appearance)
        let group = try #require(fleet.lists.projects.first { $0.id == TaskFixtures.web })
        let list = ProjectSessions(fleet: fleet, live: group.live, archived: group.archived, query: "",
                                   projectId: TaskFixtures.web)
            .background(.ground)
            .environment(\.touchLayout, true)
        try await shoot(list, size: CGSize(width: 393, height: 700), named: "asks-project-iphone-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsTheAgentsLine(appearance: String) async throws {
        let (fleet, _) = try await sample(agent: true)
        let line = VStack(spacing: 0) {
            Spacer()
            AgentLineBar(fleet: fleet, toggle: {}, open: {})
        }
        .background(.ground)
        try await shoot(line, size: CGSize(width: 900, height: 120), named: "asks-agent-line-mac-\(appearance).png", appearance)
        let panel = AgentPanel(fleet: fleet, access: AgentAccess(open: .constant(true), added: .constant(nil)) { nil },
                               drafts: PromptDrafts(directory: temporaryProfile()))
        try await shoot(panel, size: AgentPanel.size, named: "asks-agent-panel-mac-\(appearance).png", appearance)
    }

    /// A hub the person owns with acme/web and acme/api, its tasks and items, the sessions the
    /// tasks name, and three asks: a question on a task's session, an approval of a session no
    /// task names, and a question with no choices in acme/api. With `agent`, the person's agent
    /// runs there too, with no request of its own.
    private func sample(agent: Bool = false) async throws -> (Fleet, FleetTasks) {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let projects = [TaskFixtures.web, TaskFixtures.api].map {
            Project(projectId: $0, name: String($0.split(separator: "/").last ?? ""), paths: [], defaultPermissionMode: nil,
                    defaultAccount: nil, setupCommand: nil)
        }
        let titled: [(SessionId, ProjectId, String)] = [
            ("s-dark", TaskFixtures.web, "Add a dark mode toggle"), ("s-copy", TaskFixtures.web, "Write the onboarding email copy"),
            ("s-deploy", TaskFixtures.web, "Ship the pricing page"), ("s-api", TaskFixtures.api, "Summarise support tickets"),
        ]
        var hub = machine("h-hub", name: "studio", sessions: titled.map(\.0) + (agent ? ["s-agent"] : []), projects: projects,
                          personId: "p1")
        hub.hosts = [FleetHost(hostId: "h-hub", hostName: "studio", online: true, lastSeen: "")]
        for index in titled.indices { hub.sessions[index].projectId = titled[index].1 }
        if agent {
            hub.sessions[titled.count].chat = true
            hub.sessions[titled.count].personalAgent = "p1"
            hub.sessions[titled.count].title = "Juniper"
        }
        hub.pendingAsks = [
            AskFixtures.question("q1", session: "s-copy", host: "h-hub", title: "Write the onboarding email copy", entry: "e-open",
                                 text: "Which tone should the welcome email take?", asked: .now.addingTimeInterval(-25 * 60)),
            AskFixtures.approval("a1", session: "s-deploy", host: "h-hub", asked: .now.addingTimeInterval(-4 * 60)),
            AskFixtures.question("q2", session: "s-api", host: "h-hub", project: TaskFixtures.api, title: "Summarise support tickets",
                                 text: "Should the summary leave out tickets closed as spam?", choices: [],
                                 asked: .now.addingTimeInterval(-60)),
        ]
        fleet.setMachinesForTesting([hub])
        for (id, _, title) in titled {
            var script = Script(id, host: "h-hub")
            let events = [script.event(created()), script.event(.titleChanged(title: title, source: .auto)),
                          script.event(.sessionStatusChanged(status: id == "s-dark" ? .running : .idle, retryAt: nil))]
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        _ = await eventually { fleet.lists.projects.contains { $0.projectId == TaskFixtures.web } }
        let model = FleetTasks()
        model.setForTesting(hub: "h-hub", entries: TaskFixtures.entries(), tasks: TaskFixtures.items(),
                            areas: [TaskFixtures.web: TaskFixtures.areas])
        return (fleet, model)
    }

    private func shoot(_ content: some View, size: CGSize, named name: String, _ appearance: String) async throws {
        let dark = appearance == "dark"
        let view = content
            .frame(width: size.width, height: size.height)
            .environment(\.colorScheme, dark ? .dark : .light)
            .environment(\.forcedColorScheme, nil)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = host.appearance
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
#endif
