#if os(macOS)
import AppKit
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Several drafts over two projects, in the Mac's window and on an iPhone's screens: typed in,
/// left and opened again, then drawn. Attaches `drafts-<view>-<appearance>.png`; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there.
@MainActor @Suite(.serialized) struct DraftsScreenshotTests {
    private let api = "github.com/acme/api"
    private let web = "github.com/acme/web"
    private let directory = temporaryProfile()

    /// What the window has open, as `FleetView` keeps it.
    @Observable final class Window {
        var item: SidebarItem
        var draft: Draft?
        init(item: SidebarItem) { self.item = item }
    }

    private struct Shell: View {
        let fleet: Fleet
        @Bindable var window: Window
        let drafts: PromptDrafts

        var body: some View {
            DesktopShell(fleet: fleet, sheet: .constant(nil), item: $window.item, pages: .constant(PageStack()),
                         session: .constant(nil), draft: $window.draft, people: FleetPeople(fleet: fleet),
                         opened: { _ in }, perform: { _ in }, drafts: drafts)
        }
    }

    /// Writes two drafts in one project, goes from one to the other and back, and restarts.
    @Test func eachDraftComesBackAsItWasLeft() async throws {
        let fleet = try sampleFleet()
        let drafts = PromptDrafts(directory: directory)
        let window = Window(item: .project(api))
        let (host, shown) = show(Shell(fleet: fleet, window: window, drafts: drafts), size: CGSize(width: 1280, height: 640))
        defer { close(shown) }

        let first = Draft(hostId: "studio", projectId: api)
        let second = Draft(hostId: "studio", projectId: api)
        for (draft, text) in [(first, "Cache the rate limits"), (second, "Write a changelog")] {
            window.draft = draft
            #expect(await eventually { prompt(in: host) == "" })
            let field = try #require(editor(in: host))
            shown.makeFirstResponder(field)
            field.insertText(text, replacementRange: field.selectedRange())
            #expect(await eventually { drafts.load(draft.key)?.text == text })
        }
        window.draft = first
        #expect(await eventually { prompt(in: host) == "Cache the rate limits" })
        window.draft = second
        #expect(await eventually { prompt(in: host) == "Write a changelog" })
        // An empty one leaves no row behind.
        window.draft = Draft(hostId: "studio", projectId: api)
        #expect(await eventually { prompt(in: host) == "" })
        window.draft = nil
        #expect(await eventually { editor(in: host) == nil })
        #expect(drafts.unsent.map(\.text) == ["Write a changelog", "Cache the rate limits"])
        #expect(PromptDrafts(directory: directory).unsent.map(\.draft) == [second, first])
    }

    /// The machine and permissions picked in a draft come back with it, though it is opened by
    /// where it first started, as when a page covered it.
    @Test func aCoveredDraftKeepsTheMachinePicked() async throws {
        let fleet = try sampleFleet()
        var other = try #require(fleet.machines.first)
        other.hostId = "devbox"
        other.name = "devbox"
        other.sessions = []
        fleet.setMachinesForTesting(fleet.machines + [other])
        let drafts = PromptDrafts(directory: directory)
        let draft = Draft(hostId: "studio", projectId: api)
        var picked = draft
        picked.hostId = "devbox"
        let choices = PromptDrafts.Content.Choices(best: false, provider: "claude", model: "opus", accountId: "main", mode: "ask")
        drafts.save(.init(text: "Cache the rate limits", images: [], draft: picked, choices: choices), for: draft.key)
        let (host, shown) = show(DraftSessionView(fleet: fleet, draft: draft, created: { _ in }, moved: { _ in },
                                                  drafts: drafts), size: CGSize(width: 900, height: 640))
        #expect(await eventually { prompt(in: host) == "Cache the rate limits" })
        let field = try #require(editor(in: host))
        field.insertText("!", replacementRange: NSRange(location: field.string.utf16.count, length: 0))
        #expect(await eventually { drafts.load(draft.key)?.text == "Cache the rate limits!" })
        close(shown)
        #expect(drafts.load(draft.key)?.draft == picked)
        #expect(drafts.load(draft.key)?.choices == choices)
    }

    @Test(arguments: ["light", "dark"])
    func drawsDraftsOfTwoProjects(appearance: String) async throws {
        let fleet = try sampleFleet()
        let drafts = PromptDrafts(directory: directory)
        let written: [(String?, String, Int)] = [
            (api, "Cache the rate limits in Redis", 0), (web, "Add dark mode to the checkout page", 1),
            (api, "Write a changelog for the public API", 0), (nil, "What is a monad?", 0),
        ]
        let picture = Herder.Image(mediaType: "image/png", data: Data([1]))
        var kept: [Draft] = []
        for (project, text, attached) in written {
            let draft = Draft(hostId: "studio", projectId: project)
            kept.append(draft)
            drafts.save(.init(text: text, images: Array(repeating: picture, count: attached), draft: draft), for: draft.key)
        }
        for (name, item, open) in [("api", SidebarItem.project(api), kept[0]), ("web", .project(web), nil),
                                   ("sessions", .board, kept[1]), ("chats", .chats, nil)] as [(String, SidebarItem, Draft?)] {
            let window = Window(item: item)
            window.draft = open
            try await shoot(Shell(fleet: fleet, window: window, drafts: drafts), size: CGSize(width: 1280, height: 560),
                            appearance: appearance, named: "drafts-mac-\(name)")
        }
        let phone = CGSize(width: 393, height: 560)
        try await shoot(BoardView(fleet: fleet, draft: .constant(nil), drafts: drafts).background(.ground),
                        size: phone, appearance: appearance, named: "drafts-iphone-sessions")
        for (name, project) in [("api", api), ("web", web)] {
            let group = try #require(fleet.lists.projects.first { $0.id == project })
            let list = ProjectSessions(fleet: fleet, live: group.live, archived: group.archived, query: "",
                                       drafting: (draft: .constant(nil), shows: { $0.projectId == project }), drafts: drafts)
            try await shoot(list.background(.ground), size: phone, appearance: appearance, named: "drafts-iphone-\(name)")
        }
    }

    private func editor(in view: NSView) -> NSTextView? {
        if let text = view as? NSTextView, text.isEditable, !text.isFieldEditor { return text }
        return view.subviews.lazy.compactMap { editor(in: $0) }.first
    }

    private func prompt(in view: NSView) -> String? { editor(in: view)?.string }

    private func show(_ view: some View, size: CGSize) -> (NSHostingView<AnyView>, NSWindow) {
        let host = NSHostingView(rootView: AnyView(view))
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFront(nil)
        return (host, window)
    }

    private func close(_ window: NSWindow) {
        window.orderOut(nil)
        window.contentView = nil
    }

    private func shoot(_ view: some View, size: CGSize, appearance: String, named name: String) async throws {
        let suite = "drafts-screenshots-\(UUID().uuidString)"
        let store = try #require(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        store.set(true, forKey: "sidebarCollapsed")
        let dark = appearance == "dark"
        let (host, shown) = show(view.defaultAppStorage(store).environment(\.colorScheme, dark ? .dark : .light)
            .environment(\.touchLayout, size.width < 500), size: size)
        defer { close(shown) }
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        for _ in 0..<8 {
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

    /// studio with a session in each of two projects.
    private func sampleFleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let titles = [(api, "Audit webhook retries"), (web, "Upgrade date-fns to v4")]
        let ids = titles.indices.map { String(format: "01K%023d", $0) }
        let account = Account(accountId: "main", provider: "claude", label: "Main", configDir: nil, email: nil, usage: [])
        var studio = machine("studio", name: "studio", sessions: ids, projects: titles.map {
            Project(projectId: $0.0, name: String($0.0.split(separator: "/").last ?? ""), paths: [],
                    defaultPermissionMode: nil, defaultAccount: nil, setupCommand: nil)
        }, accounts: [account])
        for (index, session) in titles.enumerated() { studio.sessions[index].projectId = session.0 }
        fleet.setMachinesForTesting([studio])
        for (index, session) in titles.enumerated() {
            var script = Script(ids[index], host: "studio")
            fleet.applyForTesting(SessionUpdate(events: [
                script.event(created()), script.event(.titleChanged(title: session.1, source: .auto)),
            ], streaming: []), to: script.key)
        }
        return fleet
    }
}
#endif
