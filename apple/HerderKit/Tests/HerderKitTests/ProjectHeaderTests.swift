#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// The header of a project's list with open agent tasks (#1549): its labels keep one line each
/// at every width of the list, where "1 agent task" once left the status a column one letter
/// wide. Draws the Mac window with the list at the widths that broke, as `project-header-*.png`.
@MainActor @Suite(.serialized) struct ProjectHeaderTests {
    private static let projectId = "github.com/acme/storefront"

    /// With the Mac's controls and the iPad's, whose hit areas take more of the row.
    @Test(arguments: [("web", 1), ("storefront", 1), ("storefront-checkout-service", 12)], [CGFloat(0), 44])
    func everyLabelKeepsOneLineAtEveryWidth(project shown: (String, Int), hitSize: CGFloat) async throws {
        let (name, count) = shown
        let fleet = try await sampleFleet(name: name, count: count)
        let project = try #require(fleet.lists.projects.first { $0.projectId == Self.projectId })
        #expect(TaskWords.openAgentTasks(fleet.trackerTasks, projectId: Self.projectId) == count)
        let header = PageHeader(
            title: name, status: ProjectSessions.status(live: project.live, archived: project.archived),
            shortStatus: ProjectSessions.shortStatus(live: project.live, archived: project.archived),
            state: project.state, icon: ProjectIcon(projectId: Self.projectId, name: name, size: 30),
            switcher: Switcher(fleet: fleet, item: .constant(.project(project.id)), session: .constant(nil),
                               order: ProjectOrder(sort: .manual, stored: ""))
        ) {
            // The Activity chip's room.
            HeaderButton(symbol: "arrow.down.circle") {}
            ProjectTaskCount(fleet: fleet, projectId: Self.projectId, inHeader: true)
            BoardSortMenu(BoardSort.sessions, key: BoardSort.sessionsKey, inHeader: true)
            PaneButton(title: "New session", symbol: "plus", prominent: true) {}
            HeaderButton(symbol: "gearshape") {}
        }
        .environment(\.pageMargin, Theme.paneMargin)
        .environment(\.minimumHitSize, hitSize)
        .environment(\.touchLayout, hitSize > 0)
        let controller = NSHostingController(rootView: header)
        controller.sizingOptions = []
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 200), styleMask: [.borderless],
                              backing: .buffered, defer: false)
        window.contentView = controller.view
        // Wider, then narrower again, as a window's edge is dragged.
        let widths = Array(stride(from: CGFloat(380), through: 900, by: 20))
        for width in widths + widths.reversed() {
            window.setContentSize(NSSize(width: width, height: 200))
            // The header learns its width and its labels' from a layout, then lays out again.
            for _ in 0..<5 {
                controller.view.layoutSubtreeIfNeeded()
                try await Task.sleep(for: .milliseconds(20))
            }
            let size = controller.sizeThatFits(in: CGSize(width: width, height: 1000))
            // The controls' line and the status's under it, with the header's padding.
            #expect(size.height <= 70 + max(0, hitSize - HeaderControl.height), "a label wraps at \(width): \(size)")
            #expect(size.width <= width, "the header runs over at \(width): \(size)")
        }
    }

    /// 577 and 700 leave the list the whole window, 500 and 623 wide; 1100 puts it beside a
    /// session, 380 wide.
    @Test(arguments: [577, 700, 1100], ["storefront", "storefront-checkout-service"])
    func drawsTheListsHeader(width: Int, project: String) async throws {
        let fleet = try await sampleFleet(name: project, count: project == "storefront" ? 1 : 12)
        let id = try #require(fleet.lists.projects.first { $0.projectId == Self.projectId }).id
        let view = DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(.project(id)),
                                pages: .constant(PageStack()), session: .constant(nil), draft: .constant(nil),
                                people: FleetPeople(fleet: fleet), opened: { _ in }, perform: { _ in })
            .environment(\.colorScheme, .dark)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: 420)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let name = "project-header-\(project)-\(width).png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// A hub with a project of 17 tasks, one waiting for you, and `count` open agent tasks.
    private func sampleFleet(name: String, count: Int) async throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let hub = "header-hub"
        let ids = (0..<17).map { String(format: "01H%023d", $0) }
        var studio = machine(hub, name: "studio", sessions: ids, projects: [
            Project(projectId: Self.projectId, name: name, paths: [], defaultPermissionMode: nil,
                    defaultAccount: nil, setupCommand: nil),
        ], hosts: [FleetHost(hostId: hub, hostName: "studio", online: true, lastSeen: "2026-12-01T09:00:00Z")])
        for index in studio.sessions.indices { studio.sessions[index].projectId = Self.projectId }
        fleet.setMachinesForTesting([studio])
        for (index, id) in ids.enumerated() {
            var script = Script(id, host: hub)
            var events = [script.event(created(task: "Task \(index)", branch: "herder/\(index)")),
                          script.event(.titleChanged(title: "Task \(index)", source: .auto))]
            if index == 0 {
                events.append(script.event(.approvalRequested(approvalId: "a", turnId: "t", toolCallId: "i",
                                                              summary: "Run the tests?", routedTo: .user, reason: nil,
                                                              secret: nil, secretRequest: nil)))
            }
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        }
        let tasks = (0..<count).map {
            TaskFixtures.task(.basecamp, "\($0)", "Task \($0)", .forTheAgent, project: Self.projectId, .new)
        }
        await FleetTasks.shared.refresh(hubs: [hub]) { _, _ in .tasks(tasks: tasks) }
        // The lists rebuild a moment after the sessions change.
        try await Task.sleep(for: .milliseconds(300))
        return fleet
    }
}
#endif
