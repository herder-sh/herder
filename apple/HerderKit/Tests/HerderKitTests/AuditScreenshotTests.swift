#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Local Mac audit (not for CI): the bundled demo fleet drawn in the real window frame, every
/// section, session, page and sheet, wide and narrow, into `AUDIT_DIR`.
@MainActor @Suite(.serialized) struct AuditScreenshotTests {
    nonisolated static let dir = ProcessInfo.processInfo.environment["AUDIT_DIR"]
    nonisolated static let only = ProcessInfo.processInfo.environment["AUDIT_ONLY"]

    private func demo() async throws -> (Fleet, Task<Void, Never>) {
        let fleet = try Fleet.demo()
        let following = Task { await fleet.follow() }
        for _ in 0..<50 where fleet.lists.board(matching: "").isEmpty {
            try await Task.sleep(for: .milliseconds(100))
        }
        return (fleet, following)
    }

    @Test(.enabled(if: dir != nil)) func tour() async throws {
        let (fleet, following) = try await demo()
        defer { following.cancel() }
        let people = FleetPeople(fleet: fleet)
        await people.reload(fleet.machines)
        func on(_ group: String) -> Bool { Self.only == nil || Self.only!.split(separator: ",").contains(Substring(group)) }

        if on("sections") {
            var items: [(String, SidebarItem)] = [("board", .board), ("machines", .machines), ("chats", .chats),
                                                  ("skills", .skills), ("providers", .providers), ("hub", .hub),
                                                  ("integrations", .integrations), ("bots", .bots(nil))]
            for project in fleet.lists.projects.prefix(3) { items.append(("project-\(project.name)", .project(project.id))) }
            for (name, item) in items {
                try await both(fleet, people, item: item, named: "section-\(name)")
            }
        }
        if on("sessions") {
            var seen = Set<String>()
            for machine in fleet.machines {
                for summary in machine.sessions {
                    let key = SessionKey(hostId: machine.hostId, sessionId: summary.sessionId)
                    fleet.watch(key)
                    for _ in 0..<30 where fleet.session(key)?.loaded != true {
                        try await Task.sleep(for: .milliseconds(100))
                    }
                    let title = fleet.session(key)?.title ?? summary.sessionId
                    guard seen.insert(title).inserted else { continue }
                    let item: SidebarItem = summary.chat ? .chats : .board
                    try await both(fleet, people, item: item, session: key, named: "session-\(slug(title))")
                }
            }
        }
        if on("pages") {
            var pages: [(String, Page)] = [("you", .you), ("recovery", .recovery), ("skills", .skills),
                                           ("integrations", .integrations), ("web-artifact-hubs", .webArtifactHubs),
                                           ("bot-integration-slack", .botIntegration(.slack)),
                                           ("bot-integration-telegram", .botIntegration(.telegram)),
                                           ("remote-access", .remoteAccess(nil))]
            for machine in fleet.machines {
                pages.append(("machine-\(slug(machine.name))", .machine(machine.hostId)))
                pages.append(("people-\(slug(machine.name))", .people(machine.hostId)))
                if machine.hub != nil || !machine.hosts.isEmpty {
                    for tab in [HubPage.Tab.overview, .secrets, .logins, .usage] {
                        pages.append(("hub-\(slug(machine.name))-\(tab)", .hub(machine.hostId, tab: tab)))
                    }
                    pages.append(("web-artifacts-\(slug(machine.name))", .webArtifacts(machine.hostId)))
                }
            }
            for project in fleet.lists.projects.prefix(1) { pages.append(("project-settings", .projectSettings(projectId: project.id))) }
            for bot in fleet.lists.bots.prefix(1) {
                pages.append(("bot", .bot(hostId: bot.hostId, botId: bot.botId)))
            }
            for (name, page) in pages {
                var stack = PageStack()
                stack.open(page)
                try await both(fleet, people, item: .hub, pages: stack, named: "page-\(name)")
            }
        }
        if on("sheets") {
            let sheets: [(String, AppSheet)] = [("add-machine", .addMachine()), ("new-session", .newSession),
                                                ("new-project", .newProject), ("add-account", .addAccount),
                                                ("activity", .activity), ("import-skill", .importSkill),
                                                ("add-bot", .addBot(.slack)), ("invite", .invite(nil)),
                                                ("approve-browser", .approveBrowser), ("add-device", .addDevice)]
            for (name, sheet) in sheets {
                let view = sheet.view(fleet: fleet, drafted: { _ in }, openMachine: { _ in }, present: { _ in })
                    .frame(width: 560).frame(minHeight: 200)
                try await shoot(view.layer(.sheet), size: CGSize(width: 560, height: 720), named: "sheet-\(name)")
            }
            try await shoot(CheatSheet {}.layer(.sheet), size: CGSize(width: 720, height: 640), named: "cheat-sheet")
            try await shoot(HerderSettings().frame(width: 640, height: 520), size: CGSize(width: 640, height: 520),
                            named: "settings")
        }
    }

    private func slug(_ s: String) -> String {
        String(s.lowercased().map { $0.isLetter || $0.isNumber ? $0 : "-" }.prefix(40))
    }

    private func both(_ fleet: Fleet, _ people: FleetPeople, item: SidebarItem, session: SessionKey? = nil,
                      pages: PageStack = PageStack(), named name: String) async throws {
        try await shoot(window(fleet, people, item: item, session: session, pages: pages), collapsed: false,
                        size: CGSize(width: 1440, height: 900), named: "\(name)-wide")
        try await shoot(window(fleet, people, item: item, session: session, pages: pages), collapsed: true,
                        size: CGSize(width: 900, height: 700), named: "\(name)-narrow")
    }

    private func window(_ fleet: Fleet, _ people: FleetPeople, item: SidebarItem, session: SessionKey?,
                        pages: PageStack) -> some View {
        DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(item), pages: .constant(pages),
                     session: .constant(session), draft: .constant(nil), people: people, opened: { _ in },
                     perform: { _ in })
    }

    private func shoot(_ view: some View, collapsed: Bool = true, size: CGSize, named name: String) async throws {
        let suite = "audit-\(UUID().uuidString)"
        let store = try #require(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        store.set(collapsed, forKey: "sidebarCollapsed")
        let host = NSHostingView(rootView: view.defaultAppStorage(store)
            .environment(\.colorScheme, .dark).background(.ground))
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(120))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        if let dir = Self.dir {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(name).png"))
        }
    }
}
#endif
