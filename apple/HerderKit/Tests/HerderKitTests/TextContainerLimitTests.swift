#if os(macOS)
import AppKit
@testable import HerderKit
import Testing

/// A row's text view told its container of the same line limit on every update, which had the
/// view lay out again, and the row update again, until the app froze.
@MainActor
struct TextContainerLimitTests {
    private final class Told: NSLayoutManager {
        var changes = 0
        override func textContainerChangedGeometry(_ container: NSTextContainer) {
            changes += 1
            super.textContainerChangedGeometry(container)
        }
    }

    @Test func onlyAChangeOfTheLimitIsTold() {
        let layout = Told()
        let container = NSTextContainer(size: CGSize(width: 100, height: 100))
        layout.addTextContainer(container)
        container.limit(to: 3)
        #expect(container.maximumNumberOfLines == 3)
        #expect(container.lineBreakMode == .byTruncatingTail)
        let changes = layout.changes
        for _ in 0..<5 { container.limit(to: 3) }
        #expect(layout.changes == changes)
        container.limit(to: nil)
        #expect(container.maximumNumberOfLines == 0)
        #expect(container.lineBreakMode == .byWordWrapping)
    }
}
#endif
