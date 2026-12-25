#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws a session's transcript as the session view lays it out, in light and dark, at the Mac's
/// transcript width and an iPhone's: `reading`, a prompt and a finished turn's reply in rich
/// Markdown, and `details`, a turn's work opened, the events between turns, and the states a
/// message from this device goes through; `stress`, long names, paths, links and a wide table. Attaches each, and with `HERDER_SCREENSHOT_DIR` set,
/// also writes them there as `transcript-<scene>-<device>-<scheme>.png`.
@MainActor @Suite(.serialized) struct TranscriptScreenshotTests {
    static let devices: [(String, CGFloat)] = [("mac", 760), ("iphone", 390)]

    @Test(arguments: ["reading", "details", "stress"], [ColorScheme.light, .dark])
    func drawsTheTranscript(scene: String, scheme: ColorScheme) async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let key = SessionKey(hostId: "studio", sessionId: "01TRANSCRIPT")
        let blocks = scene == "reading" ? Self.reading : scene == "details" ? Self.details : Self.stress
        let expanded: Set<String> = scene == "details" ? ["work-t2", "tools-t2/c1"] : []
        for (device, width) in Self.devices {
            // Not lazy, though the session view's stack is: that one scrolls, and this window takes its
            // height from its content. A lazy stack's height is a guess from the rows its window shows,
            // so the two never settled, and macOS 27 ends the process for it.
            let view = VStack(alignment: .leading, spacing: 16) {
                ForEach(blocks) { TranscriptBlockView(block: $0, fleet: fleet, key: key, open: { _ in }) }
            }
            .padding(Theme.paneMargin)
            .frame(width: width)
            // The session view's ground, as it draws the transcript.
            .background(.ground)
            .environment(\.transcriptExpanded, .constant(expanded))
            .environment(\.colorScheme, scheme)
            try await shoot(view, width: width, dark: scheme == .dark,
                            named: "transcript-\(scene)-\(device)-\(scheme == .dark ? "dark" : "light").png")
        }
    }

    private func shoot(_ view: some View, width: CGFloat, dark: Bool, named name: String) async throws {
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: 2400)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = host.appearance
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        host.frame.size.height = host.fittingSize.height
        host.layoutSubtreeIfNeeded()
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    static let reply = """
    The flake is a race in the payment step: WebKit loads the card iframe late, and the test clicks \
    **Pay** before the field is ready. Chromium and Firefox pass 20 out of 20.

    ## What changed

    - `checkout.spec.ts` waits until the card field is editable before it pays.
    - The retry in `playwright.config.ts` is gone, so a real failure shows on the first run.
      It hid this race for weeks.
    - Nothing outside the test changed.

    **Before you merge:**

    1. Run the suite once on CI with `--project=webkit`.
    2. Check #212 for the staging run.

    ```ts
    await expect(page.frameLocator("#card").locator("input")).toBeEditable()
    await page.getByRole("button", { name: "Pay" }).click() // 20 of 20 on WebKit
    ```

    | Browser  | Before | After |
    |----------|-------:|------:|
    | Chromium | 20/20  | 20/20 |
    | Firefox  | 20/20  | 20/20 |
    | WebKit   | 16/20  | 20/20 |

    > The iframe's load time varies with the runner, so the old test passed most of the time.

    See https://github.com/acme/web/actions/runs/123456789/job/987654321 for the run.
    """

    static let calls = [
        ToolCall(id: "c1", name: "Bash", kind: .command, summary: "pnpm playwright test checkout --project=webkit --repeat-each=20",
                 outcome: .ok, output: "20 passed (1.4m)", moreLines: 12),
        ToolCall(id: "c2", name: "Read", kind: .read, summary: "web/e2e/checkout.spec.ts", outcome: .ok),
        ToolCall(id: "c3", name: "Edit", kind: .edit, summary: "web/e2e/checkout.spec.ts", outcome: .ok, added: 4, removed: 1),
        ToolCall(id: "c4", name: "Grep", kind: .search, summary: "frameLocator\\(\"#card\"\\)", outcome: .failed,
                 output: "rg: regex parse error"),
        ToolCall(id: "c5", name: "Bash", kind: .command, summary: "git push", outcome: .running),
    ]

    static let reading: [TranscriptBlock] = [
        .user(id: "u1", text: "The checkout e2e test fails about one CI run in five. Find out why and fix it.", outgoing: nil),
        .work(TurnWork(turnId: "t1", duration: 65, blocks: [])),
        .assistant(id: "a1", text: reply, streaming: false),
    ]

    static let details: [TranscriptBlock] = [
        .user(id: "u2", text: "Carry on here: run `checkout.spec.ts` in WebKit until it passes 20 times in a row.", outgoing: nil),
        .work(TurnWork(turnId: "t2", duration: 312, blocks: [
            .reasoning(id: "r1", text: "The iframe is cross-origin, so the locator needs frameLocator. I should check whether "
                       + "the retry hides other failures before removing it, and run WebKit alone first.", streaming: false),
            .tools(id: "tools-t2/c1", calls: calls),
            .assistant(id: "a2", text: "WebKit passes 20 of 20 now. Pushing the branch.", streaming: false),
            .tools(id: "tools-t2/c6", calls: [ToolCall(id: "c6", name: "Bash", kind: .command, summary: "gh pr create --fill",
                                                       outcome: .ok, output: "https://github.com/acme/web/pull/212")]),
        ])),
        .assistant(id: "a3", text: "Done. The fix is on #212, and WebKit passes 20 out of 20.", streaming: false),
        .notice(Notice(id: 1, text: "Pull request #212 linked: Wait for the card field before paying", tone: .info)),
        .notice(Notice(id: 2, text: "Turn failed: rate limited", tone: .error, detail: "429 Too Many Requests · retry after 30s")),
        .handoff(Handoff(id: 3, kind: .model, from: Handoff.Side(provider: "claude", model: "opus", accountId: "main"),
                         to: Handoff.Side(provider: "claude", model: "sonnet", accountId: "main"))),
        .user(id: "u3", text: "Fix it and push", outgoing: nil, followUp: FollowUp(reason: .ciFailed, pr: 212, headSha: "abc123")),
        .user(id: "u4", text: "Also run the Firefox suite.", outgoing: Outgoing(text: "Also run the Firefox suite.")),
        .user(id: "u5", text: "And Safari on iOS.",
              outgoing: Outgoing(text: "And Safari on iOS.", state: .failed("the machine is offline"))),
        .held(id: "h1", text: "Then open the PR for review."),
        .working(since: nil, waiting: false),
    ]

    static let longAccount = "platform-oncall-shared-claude-max@a-very-long-company-domain.example.com"

    static let stress: [TranscriptBlock] = [
        .user(id: "u6", text: "Review https://github.com/acme/web/pull/212/files#diff-3f1c9e0a7b5d2c4e6f8a0b1c2d3e4f5a6b7c8d9e and "
              + "say whether the iframe wait is safe for every locale.", outgoing: nil,
              agentMessage: AgentMessage(senderSessionId: "01JSENDERSESSIONWITHAVERYLONGID", messageId: "m1", hopCount: 1,
                                         permissionCeiling: .ask)),
        .work(TurnWork(turnId: "t6", duration: 7_384, blocks: [
            .tools(id: "tools-t6/c1", calls: [
                ToolCall(id: "c1", name: "Read", kind: .read,
                         summary: "web/src/features/checkout/payment/providers/stripe/elements/CardFieldIframeLoader.tsx",
                         outcome: .ok),
            ]),
        ])),
        .assistant(id: "a6", text: """
        It is safe. `CardFieldIframeLoaderWithLocaleFallbackAndRetry` waits on the same event in every locale.

        | Locale | Iframe load (p50) | Iframe load (p99) | Card field editable after | Notes from the staging run |
        |---|---:|---:|---:|---|
        | en-US | 180 ms | 1.9 s | 210 ms | The baseline every other locale is compared against |
        | ja-JP | 240 ms | 2.6 s | 290 ms | Font loading adds about 50 ms before the field is ready |

        ```sh
        pnpm playwright test e2e/checkout.spec.ts --project=webkit --repeat-each=20 --grep "pays with a saved card in every supported locale"
        ```
        """, streaming: false),
        .notice(Notice(id: 7, text: "Turn failed: the account \(longAccount) reached its usage limit; herder continued on another account",
                       tone: .error)),
        .handoff(Handoff(id: 8, kind: .account,
                         from: Handoff.Side(provider: "claude", model: "opus", accountId: longAccount),
                         to: Handoff.Side(provider: "claude", model: "opus", accountId: "backup-claude-max@example.com"))),
        .user(id: "u7", text: "Rebase", outgoing: nil, followUp: FollowUp(reason: .conflicting, pr: 1_234_567, headSha: "abc123")),
    ]
}
#endif
