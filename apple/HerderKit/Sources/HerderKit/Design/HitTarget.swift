import SwiftUI

extension EnvironmentValues {
    /// The smallest hit area a control takes: 44 points on iOS and iPadOS; none on the Mac,
    /// whose denser 28 to 34 point controls are their own hit areas.
    @Entry var minimumHitSize: CGFloat = {
        #if os(iOS)
        44
        #else
        0
        #endif
    }()
}

extension View {
    /// Pads a control out to the platform's minimum hit area, around its unchanged visible
    /// size. Goes last in a button's label, after its background.
    func hitTarget() -> some View {
        modifier(HitTarget())
    }
}

private struct HitTarget: ViewModifier {
    @Environment(\.minimumHitSize) private var minimum

    func body(content: Content) -> some View {
        content
            .frame(minWidth: minimum, minHeight: minimum)
            .contentShape(.rect)
    }
}

extension View {
    /// Grows a small control's hit area out to the platform's minimum without moving or
    /// resizing it: for a glyph in an overlay, a chip or a line of text, where `hitTarget()`'s
    /// larger frame would push the layout about.
    func hitOutset() -> some View {
        modifier(HitOutset())
    }
}

private struct HitOutset: ViewModifier {
    @Environment(\.minimumHitSize) private var minimum
    @State private var size = CGSize.zero

    func body(content: Content) -> some View {
        let short = min(size.width, size.height)
        content
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0 }
            .contentShape(.rect.inset(by: -max(0, (minimum - short) / 2)))
    }
}
