import SwiftUI

extension View {
    /// Fades the lower edge of the scroll view in it while there is more below, so content cut
    /// off at its height reads as more to scroll to rather than as broken. At the end, as one
    /// anchored to its bottom starts, its last line stays whole.
    func fadesLowerEdge() -> some View {
        modifier(LowerEdgeFade())
    }
}

private struct LowerEdgeFade: ViewModifier {
    @State private var more = false

    func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.y + geometry.containerSize.height < geometry.contentSize.height - 1
            } action: { _, more in
                self.more = more
            }
            .mask {
                VStack(spacing: 0) {
                    Color.black
                    if more {
                        LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                            .frame(height: Space.p24)
                    }
                }
            }
    }
}
