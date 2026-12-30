#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws Tasks with made-up tasks (`TaskFixtures`) in light and dark: the Mac board on one
/// project in lanes by area and on All projects in lanes by project, a task's page over the
/// board, the areas sheet and an area's page; the iPhone's board and its Needs you list.
/// Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `tasks-<screen>-<appearance>.png`.
@MainActor @Suite(.serialized) struct TasksScreenshotTests {
    nonisolated static let appearances = ["light", "dark"]

    @Test(arguments: appearances) func drawsOneProjectInLanesByArea(appearance: String) async throws {
        let (fleet, model) = try await sample()
        try await shoot(mac(fleet, TasksView(fleet: fleet, only: TaskFixtures.web, model: model)),
                        size: CGSize(width: 1440, height: 900), named: "tasks-mac-areas-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsAllProjectsInLanesByProject(appearance: String) async throws {
        let (fleet, model) = try await sample()
        BoardLaneChoices.shared.set(true, for: nil)
        defer { BoardLaneChoices.shared.set(false, for: nil) }
        try await shoot(mac(fleet, TasksView(fleet: fleet, model: model)),
                        size: CGSize(width: 1440, height: 900), named: "tasks-mac-projects-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsATasksPageOverTheBoard(appearance: String) async throws {
        let (fleet, model) = try await sample()
        try await shoot(mac(fleet, TasksView(fleet: fleet, only: TaskFixtures.web, model: model, selected: "h-hub/e-checking")),
                        size: CGSize(width: 1440, height: 900), named: "tasks-mac-page-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsTheAreas(appearance: String) async throws {
        let (fleet, model) = try await sample()
        let key = AreaKey(hub: "h-hub", projectId: TaskFixtures.web)
        let list = ScrollView { AreasList(fleet: fleet, model: model, key: key) { _ in }.padding(Space.p20) }
            .layer(.sheet)
        try await shoot(list, size: CGSize(width: 520, height: 520), named: "tasks-areas-\(appearance).png", appearance)
        let page = ScrollView {
            AreaPage(fleet: fleet, model: model, key: key, areaId: "a-design", open: { _ in }, gone: {}).padding(Space.p20)
        }
        .layer(.sheet)
        try await shoot(page, size: CGSize(width: 520, height: 520), named: "tasks-area-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsTheIPhonesBoard(appearance: String) async throws {
        let (fleet, model) = try await sample()
        let board = TasksView(fleet: fleet, only: TaskFixtures.web, model: model, phone: true, stage: .working)
            .environment(\.touchLayout, true)
        try await shoot(board, size: CGSize(width: 393, height: 852), named: "tasks-iphone-board-\(appearance).png", appearance)
        let needs = TasksNeedsYouPage(fleet: fleet, model: model, projectId: nil).environment(\.touchLayout, true)
        try await shoot(needs, size: CGSize(width: 393, height: 852), named: "tasks-iphone-needs-you-\(appearance).png", appearance)
        let page = TaskPage(fleet: fleet, model: model, id: "h-hub/e-question").environment(\.touchLayout, true)
        try await shoot(page, size: CGSize(width: 393, height: 852), named: "tasks-iphone-page-\(appearance).png", appearance)
    }

    @Test(arguments: appearances) func drawsUnlinkedBasecampToDosOnlyWithTheToggle(appearance: String) async throws {
        let unlinked = [
            TaskFixtures.task(.basecamp, "7101", "Order the team lunch", .assignedToMe, project: nil, .new),
            TaskFixtures.task(.basecamp, "7102", "Renew the domain", .assignedToMe, project: nil, .new),
        ]
        let (fleet, model) = try await sample(extraItems: unlinked)
        defer { UserDefaults.standard.removeObject(forKey: TaskBoardView.unlinkedKey) }
        for on in [false, true] {
            UserDefaults.standard.set(on, forKey: TaskBoardView.unlinkedKey)
            try await shoot(mac(fleet, TasksView(fleet: fleet, model: model)), size: CGSize(width: 1440, height: 900),
                            named: "tasks-mac-unlinked-\(on ? "on" : "off")-\(appearance).png", appearance)
        }
    }

    @Test(arguments: appearances) func drawsAnOfflineHubAsANote(appearance: String) async throws {
        let (fleet, model) = try await sample(offlineHub: true)
        try await shoot(mac(fleet, TasksView(fleet: fleet, model: model)),
                        size: CGSize(width: 1440, height: 900), named: "tasks-mac-offline-\(appearance).png", appearance)
        let board = TasksView(fleet: fleet, model: model, phone: true, stage: .working).environment(\.touchLayout, true)
        try await shoot(board, size: CGSize(width: 393, height: 852), named: "tasks-iphone-offline-\(appearance).png", appearance)
    }

    private func mac(_ fleet: Fleet, _ view: TasksView) -> some View {
        MacPane(fleet: fleet, view: view)
    }

    /// The Mac's pane, its status read in its body as `DesktopShell` reads it.
    private struct MacPane: View {
        let fleet: Fleet
        var view: TasksView

        var body: some View {
            var board = view
            board.noteInHeader = true
            return Pane(fleet: fleet, title: "Tasks", status: TasksView.status(fleet, model: view.model),
                        note: TasksView.offlineNote(fleet, model: view.model)) { board } actions: { EmptyView() }
                .background(.ground)
        }
    }

    /// A hub the person owns with acme/web and acme/api, its tasks and items, and the sessions
    /// the tasks name; with `offlineHub`, also a second hub, draugelis, herder doesn't reach.
    private func sample(offlineHub: Bool = false, extraItems: [TrackerTask] = []) async throws -> (Fleet, FleetTasks) {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let projects = [TaskFixtures.web, TaskFixtures.api].map {
            Project(projectId: $0, name: String($0.split(separator: "/").last ?? ""), paths: [], defaultPermissionMode: nil,
                    defaultAccount: nil, setupCommand: nil)
        }
        var hub = machine("h-hub", name: "studio", sessions: ["s-dark", "s-api"], projects: projects)
        hub.hosts = [FleetHost(hostId: "h-hub", hostName: "studio", online: true, lastSeen: "")]
        hub.sessions[0].projectId = TaskFixtures.web
        hub.sessions[1].projectId = TaskFixtures.api
        var machines = [hub]
        if offlineHub {
            machines.append(machine("h-draugelis", name: "draugelis", sessions: [],
                                    hosts: [FleetHost(hostId: "h-draugelis", hostName: "draugelis", online: false, lastSeen: "")],
                                    connection: .disconnected(error: "gone")))
        }
        fleet.setMachinesForTesting(machines)
        for (id, title) in [("s-dark", "Add a dark mode toggle"), ("s-api", "Summarise support tickets")] {
            var script = Script(id, host: "h-hub")
            let events = [script.event(created()), script.event(.titleChanged(title: title, source: .auto)),
                          script.event(.sessionStatusChanged(status: .running, retryAt: nil))]
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        _ = await eventually { fleet.lists.projects.contains { $0.projectId == TaskFixtures.web } }
        let model = FleetTasks()
        model.setForTesting(hub: "h-hub", entries: TaskFixtures.entries(), tasks: TaskFixtures.items() + extraItems,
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
        for _ in 0..<5 {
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
