#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the feedback surfaces, the Activity list and a job's detail, the toasts, and the marks
/// that report state (status glyphs, job badges, the Activity ring, flow progress, signal chips),
/// in dark and light at the Mac's and an iPhone's width, and attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `feedback-<surface>-<device>-<scheme>.png`.
@MainActor struct FeedbackScreenshotTests {
    static let devices: [(String, Double)] = [("mac", 560), ("iphone", 390)]
    static let schemes: [ColorScheme] = [.dark, .light]

    @Test(arguments: [0, 1], [0, 1])
    func drawsTheActivityList(device: Int, scheme: Int) throws {
        let (name, width) = Self.devices[device]
        try shoot(ActivityList(items: FeedbackFixtures.items(), clear: {}, open: { _ in }, retry: { _ in })
            .frame(width: width), "activity-\(name)", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1])
    func drawsTheEmptyActivityList(scheme: Int) throws {
        try shoot(ActivityList(items: [], clear: {}, open: { _ in }, retry: { _ in }).frame(width: 390),
                  "activity-empty-iphone", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1], [0, 1])
    func drawsAJobsDetail(device: Int, scheme: Int) throws {
        let fleet = try FeedbackFixtures.fleet()
        let key = JobKey(hostId: "work-mbp", kind: .updateHerder)
        fleet.activity.enqueue(key, update: HerderUpdateJob(when: .idle, answer: .accepted,
                                                            stage: .waitingForIdle(runningTurns: 2)))
        let (name, width) = Self.devices[device]
        try shoot(ActivityDetail(fleet: fleet, key: key, back: {}).frame(width: width),
                  "activity-detail-\(name)", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1], [0, 1])
    func drawsAFailedJobsDetail(device: Int, scheme: Int) throws {
        let fleet = try FeedbackFixtures.fleet()
        let key = JobKey(hostId: "work-mbp", kind: .updateHerder)
        fleet.activity.enqueue(key, update: HerderUpdateJob(
            when: .idle, answer: .refused(HerderError.Unreachable(detail: "connection refused").message)))
        let (name, width) = Self.devices[device]
        try shoot(ActivityDetail(fleet: fleet, key: key, back: {}).frame(width: width),
                  "activity-failed-\(name)", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1])
    func drawsAFailuresDetails(scheme: Int) throws {
        let toast = Toast.failure("Could not save report.md",
                                  HerderError.Local(detail: "cannot write the file: open ~/Downloads/report.md: Permission denied"))
        try shoot(ToastDetails(toast: toast).frame(width: 520, height: 280), "toast-details-mac", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1], [0, 1])
    func drawsTheToasts(device: Int, scheme: Int) throws {
        let toasts = [
            Toast(text: "Archived “UI rethink”", undo: SessionKey(hostId: "h1", sessionId: "s1")),
            Toast(text: "Saved to Downloads"),
            Toast.failure("Could not save report.md", HerderError.Unreachable(detail: "connection refused")),
        ]
        var fleets: [Fleet] = []
        for toast in toasts {
            let fleet = try FeedbackFixtures.fleet()
            fleet.toast = toast
            fleets.append(fleet)
        }
        let (name, width) = Self.devices[device]
        let view = VStack(spacing: 0) {
            ForEach(Array(fleets.enumerated()), id: \.offset) { _, fleet in
                ToastView(fleet: fleet).frame(height: 88)
            }
        }
        .frame(width: width)
        try shoot(view, "toasts-\(name)", Self.schemes[scheme])
    }

    @Test(arguments: [0, 1])
    func drawsTheMarks(scheme: Int) throws {
        try shoot(FeedbackMarks().frame(width: 560), "marks-mac", Self.schemes[scheme])
    }

    /// Draws `view` in a borderless window, as `DesignGalleryScreenshotTests` does: text,
    /// tooltips and the running pulse are AppKit's, which `ImageRenderer` leaves out.
    private func shoot(_ view: some View, _ surface: String, _ scheme: ColorScheme) throws {
        let dark = scheme == .dark
        let root = view.padding(Space.p16).background(Theme.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, surface.hasSuffix("iphone"))
        let host = NSHostingView(rootView: root)
        host.frame = CGRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let name = "feedback-\(surface)-\(dark ? "dark" : "light").png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}

@MainActor private enum FeedbackFixtures {
    static func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw HerderError.Local(detail: "no profile")
        }
        return fleet
    }

    /// A job in every group, as many as the popover shows without scrolling: a login waiting on
    /// the user, an update running and the next install on its machine queued, then what
    /// finished, a warning, a cancelled login and two failures among them.
    static func items() -> [ActivityItem] {
        let now = Date.now
        return [
            item(.add("ops-team-shared@acme-corporation.example.com"), on: "build-server-eu-west-1", .running, "claude"),
            item(.install("codex"), on: "work-mbp", .installing, "codex", before: "0.48.0"),
            item(.install("codex"), on: "trash-can-01", .queued, "codex", before: "0.48.0"),
            item(.install("claude"), on: "work-mbp", .updated(from: "2.1.303", to: "2.1.310"), "claude",
                 ended: now.addingTimeInterval(-120), warnings: [
                    VendorWarning(title: "2 Claude installs on this machine", detail: "",
                                  fix: "npm uninstall -g @anthropic-ai/claude-code"),
                 ]),
            item(.relogin("work"), on: "work-mbp", .ended, "claude", ended: now.addingTimeInterval(-200)),
            item(.install("opencode"), on: "trash-can-01", .failed("npm: EACCES on /usr/local/lib · exit 243"),
                 "opencode", ended: now.addingTimeInterval(-60), fixable: true),
            item(.hub, on: "devbox", .needsNewerHerder, "", ended: now.addingTimeInterval(-90)),
        ]
    }

    private static func item(_ kind: JobKind, on machine: String, _ progress: JobProgress, _ provider: Provider,
                             before: String? = nil, ended: Date? = nil, warnings: [VendorWarning] = [],
                             fixable: Bool = false) -> ActivityItem {
        let key = JobKey(hostId: machine, kind: kind)
        return ActivityItem(key: key, progress: progress, text: JobText(
            machine: machine, title: key.title(machine: machine, provider: provider, progress: progress, updating: before != nil),
            detail: progress.detail(machine: machine, before: before), warnings: warnings), ended: ended, fixable: fixable)
    }
}

/// Every mark that reports state, one row each.
private struct FeedbackMarks: View {
    var body: some View {
        let states: [SessionState] = [.needsYou, .error, .done, .running, .waiting, .idle, .archived, .moved]
        let jobs: [JobProgress] = [.queued, .starting, .running, .installing, .added, .ended, .failed("x"),
                                   .needsNewerHerder]
        VStack(alignment: .leading, spacing: 18) {
            row("StatusGlyph") {
                ForEach(states, id: \.self) { state in
                    VStack(spacing: 4) {
                        StatusGlyph(state: state, pulses: false)
                        Text(state.label).font(.caption2).foregroundStyle(Theme.secondary)
                    }
                }
            }
            row("JobGlyph") { ForEach(jobs, id: \.label) { JobGlyph(progress: $0) } }
            VStack(alignment: .leading, spacing: 6) {
                ForEach(jobs, id: \.label) { JobBadge(progress: $0) }
            }
            row("ActivityRing") {
                ForEach(Array(rings.enumerated()), id: \.offset) { _, summary in
                    HStack(spacing: 6) { ActivityRing(summary: summary); Text(summary.title).font(.caption) }
                }
            }
            row("Usage") {
                ForEach([20.0, 75, 95], id: \.self) { UsageBar(percent: $0).frame(width: 80) }
            }
            FlowProgress(steps: ["Install", "Approve", "Done"], current: 1)
            WarningCard(warning: VendorWarning(
                title: "2 Claude installs on this machine",
                detail: "The update went to the copy at ~/.local/bin/claude. An npm copy at /opt/homebrew/bin/claude may come first on PATH for other tools.",
                fix: "npm uninstall -g @anthropic-ai/claude-code"), machine: "work-mbp")
        }
        .foregroundStyle(Theme.text)
    }

    private var rings: [ActivitySummary] {
        [ActivitySummary([.installing, .queued, .added]), ActivitySummary([.running, .installing]),
         ActivitySummary([.added, .installed("1.0")]), ActivitySummary([.added, .failed("x")])]
    }

    private func row(_ title: String, @ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 14) {
            Text(title).font(.caption.monospaced()).foregroundStyle(Theme.tertiary).frame(width: 96, alignment: .leading)
            content()
        }
    }
}
#endif
