import SwiftUI

/// A row of a `SettingsGroup` that opens in place: a mark, the title, its value in a few words
/// and a disclosure chevron, then `content` under it while open. For something whose facts and
/// controls are short enough to stay on its page, such as one way into a fleet; an object with
/// a page of its own is a `DataRow` with `open`, whose chevron points right and stays.
///
/// In the touch layout (`touchLayout`, an iPhone's width) the value goes under the title, as a
/// `DataRow`'s subtitle, and wraps rather than being cut to nothing.
///
/// On the Mac the chevron points right and turns down as the row opens, as in System Settings
/// and the Finder; on iOS it points down and turns up.
///
/// Do: a value that states the row's state now ("Working", "Not set up"); content padded by
/// the row's cell padding. Don't: open several at once on a long page (keep one `open` in the
/// page's state), or put a primary action in a row that is closed.
struct DisclosureRow<Leading: View, Content: View>: View {
    let title: String
    var value = ""
    @Binding var isExpanded: Bool
    @ViewBuilder var leading: Leading
    @ViewBuilder var content: Content
    @State private var hovered = false
    @Environment(\.touchLayout) private var touch

    init(title: String, value: String = "", isExpanded: Binding<Bool>,
         @ViewBuilder leading: () -> Leading, @ViewBuilder content: () -> Content) {
        self.title = title
        self.value = value
        self._isExpanded = isExpanded
        self.leading = leading()
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(Motion.standard) { isExpanded.toggle() }
            } label: {
                HStack(spacing: Space.p12) {
                    leading
                    if touch {
                        VStack(alignment: .leading, spacing: Space.p2) {
                            Text(title.unbroken).font(Theme.label).foregroundStyle(Theme.text)
                                .lineLimit(2).fixedSize(horizontal: false, vertical: true)
                            if !value.isEmpty {
                                Text(value).font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.secondary)
                                    .lineLimit(2).fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        Text(title).font(Theme.label).foregroundStyle(Theme.text)
                            .lineLimit(1).layoutPriority(1)
                        Spacer(minLength: Space.p8)
                        Text(value).font(Theme.body.monospacedDigit()).foregroundStyle(Theme.secondary)
                            .lineLimit(1).truncationMode(.middle)
                    }
                    chevron
                }
                .padding(.horizontal, Theme.cellPadding)
                .padding(.vertical, touch ? Space.p8 : 0)
                .frame(maxWidth: .infinity, minHeight: Theme.rowHeight, alignment: .leading)
                .background(hovered ? Theme.hover : .clear)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .animation(Motion.quick, value: hovered)
            .accessibilityValue(value)
            .accessibilityHint(isExpanded ? "Hides its details" : "Shows its details")
            if isExpanded {
                content
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Theme.cellPadding)
                    .padding(.bottom, Theme.cellPadding)
            }
        }
    }

    private var chevron: some View {
        #if os(macOS)
        return Image(systemName: "chevron.right")
            .font(.caption.weight(.semibold))
            .foregroundStyle(Theme.tertiary)
            .rotationEffect(.degrees(isExpanded ? 90 : 0))
        #else
        return Image(systemName: "chevron.down")
            .font(.caption.weight(.semibold))
            .foregroundStyle(Theme.tertiary)
            .rotationEffect(.degrees(isExpanded ? 180 : 0))
        #endif
    }
}

extension DisclosureRow where Leading == EmptyView {
    init(title: String, value: String = "", isExpanded: Binding<Bool>, @ViewBuilder content: () -> Content) {
        self.init(title: title, value: value, isExpanded: isExpanded, leading: { EmptyView() }, content: content)
    }
}
