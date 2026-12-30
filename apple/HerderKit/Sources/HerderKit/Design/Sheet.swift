import SwiftUI

/// A sheet in herder's style: a header with a close button, scrolling content, and a footer
/// with the primary action. A create sheet is short: its fields, at most one line of hint, by
/// the footer's button, and no terminal; what it starts runs in Activity.
struct SheetScaffold<Content: View, Footer: View>: View {
    let title: String
    var subtitle = ""
    /// The sheet's height on the Mac; its content scrolls within it.
    var height: CGFloat = 620
    /// The sheet's one line of hint, beside its button.
    var hint = ""
    /// Something it started is under way: it cannot be closed until that ends.
    var busy = false
    /// Goes back a step of a guided sheet: Back leads the footer on the Mac, and sits over the
    /// title on iPhone, as a navigation bar's.
    var back: (() -> Void)?
    @ViewBuilder var content: Content
    @ViewBuilder var footer: Footer
    @Environment(\.dismiss) private var dismiss
    @Environment(\.touchLayout) private var touch
    @Environment(\.sheetRoom) private var room
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: Space.p12) {
                VStack(alignment: .leading, spacing: Space.p4) {
                    if touch, let back {
                        Button(action: back) { Label("Back", systemImage: "chevron.left") }
                            .buttonStyle(.plain)
                            .foregroundStyle(Theme.accent)
                            .font(Theme.body)
                            .accessibilityIdentifier("sheet-back")
                    }
                    // As tall as the close button, so the title's line sits level with its ×.
                    Text(title).font(Theme.heading).foregroundStyle(Theme.text)
                        .frame(minHeight: ControlHeight.md)
                    if !subtitle.isEmpty {
                        Text(subtitle).font(Theme.body).foregroundStyle(Theme.secondary)
                    }
                }
                Spacer(minLength: 0)
                IconButton(symbol: "xmark", help: "Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(busy)
            }
            .padding(.horizontal, Space.p20)
            .padding(.top, Space.p20)
            .padding(.bottom, Space.p16)
            ScrollView {
                VStack(alignment: .leading, spacing: Space.p20) { content }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.p20)
                    .padding(.bottom, Space.p20)
            }
            // A sheet with nothing to put there, such as a list of choices on iPhone, has no footer.
            if Footer.self != EmptyView.self || !hint.isEmpty || back != nil && !touch {
                footerBar
            }
        }
        .layer(.sheet)
        .interactiveDismissDisabled(busy)
        #if os(macOS)
        // A size of its own, AppKit sizes the sheet's window from it, and no taller than the
        // window it comes up over: Join's 760 points over a fresh Mac's short Welcome window
        // hung off the screen, its header and button cut off (0.28.2). A test drawing the
        // iPhone's sheet on the Mac sets `touchLayout`: full width and up to its height, as there.
        .frame(width: touch ? nil : 560, height: touch ? nil : max(240, min(height, room)))
        .frame(minHeight: touch ? 240 : nil, idealHeight: touch ? height : nil, maxHeight: touch ? height : nil)
        #else
        // The sheet's own glass would show the screen behind it under the footer, by the home
        // indicator.
        .presentationBackground(Theme.sheet)
        #endif
        .forcedColorScheme()
    }

    /// The divider, then the hint and the buttons.
    private var footerBar: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Theme.stroke).frame(height: 1)
            Group {
                if typeSize.isAccessibilitySize {
                    // The hint over the buttons at the largest sizes: beside them it was down
                    // to a letter a line.
                    VStack(alignment: .leading, spacing: Space.p8) {
                        if !hint.isEmpty { hintText }
                        HStack(spacing: Space.p12) {
                            backButton
                            footer
                        }
                    }
                } else {
                    HStack(spacing: Space.p12) {
                        backButton
                        if !hint.isEmpty { hintText }
                        footer
                    }
                }
            }
            .padding(.horizontal, Space.p20)
            .padding(.vertical, Space.p16)
        }
    }

    /// The Mac's Back, leading the footer; on iPhone it sits over the title.
    @ViewBuilder private var backButton: some View {
        if !touch, let back {
            Button("Back", action: back)
                .buttonStyle(.secondary)
                .fixedSize()
                .accessibilityIdentifier("sheet-back")
        }
    }

    private var hintText: some View {
        Text(LocalizedStringKey(hint)).font(Theme.meta).foregroundStyle(Theme.tertiary)
            .lineLimit(2).fixedSize(horizontal: false, vertical: true)
    }
}

extension EnvironmentValues {
    /// The height of the window a Mac sheet comes up over, which the sheet keeps within.
    @Entry var sheetRoom: CGFloat = .infinity
}

/// A numbered step of a sheet: its number in a circle, its title, then what it asks for.
struct NumberedStep<Content: View>: View {
    let number: Int
    let title: String
    @ViewBuilder var content: Content

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            Text("\(number)")
                .font(Theme.caption.monospacedDigit())
                .foregroundStyle(Theme.secondary)
                .frame(width: 22, height: 22)
                .background(Theme.raised, in: .circle)
            VStack(alignment: .leading, spacing: Space.p12) {
                Text(title).font(Theme.title).foregroundStyle(Theme.text)
                    .frame(minHeight: 22)
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// One-of-several choice as large chips; wraps onto more lines when needed.
struct ChoiceChips<Value: Hashable>: View {
    let options: [(value: Value, label: String, detail: String)]
    @Binding var selection: Value

    var body: some View {
        FlowLayout(spacing: Space.p8) {
            ForEach(options, id: \.value) { option in
                let selected = option.value == selection
                Button { selection = option.value } label: {
                    VStack(alignment: .leading, spacing: Space.p2) {
                        Text(option.label).font(Theme.label).foregroundStyle(Theme.text)
                        if !option.detail.isEmpty {
                            Text(option.detail).font(Theme.meta).foregroundStyle(Theme.secondary)
                        }
                    }
                    .padding(.horizontal, Space.p12)
                    .padding(.vertical, Space.p8)
                    .frame(minHeight: ControlHeight.lg)
                    .selectionFill(in: .rect(cornerRadius: Radius.sm), selected: selected)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
    }
}

/// Lays children out left to right, wrapping onto new lines, each line's children centred on
/// it; a child wider than a line gets one to itself and wraps within it.
struct FlowLayout: Layout {
    var spacing: CGFloat = 8
    /// Between lines; `spacing` when not set.
    var lineSpacing: CGFloat?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = rows(width: proposal.width ?? .infinity, subviews: subviews)
        let height = rows.map(\.height).reduce(0, +) + (lineSpacing ?? spacing) * CGFloat(max(rows.count - 1, 0))
        return CGSize(width: rows.map(\.width).max() ?? 0, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in rows(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for (index, size) in row.items {
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += row.height + (lineSpacing ?? spacing)
        }
    }

    private typealias Row = (items: [(index: Int, size: CGSize)], width: CGFloat, height: CGFloat)

    private func rows(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var current: Row = ([], 0, 0)
        for index in subviews.indices {
            var size = subviews[index].sizeThatFits(.unspecified)
            if size.width > width { size = subviews[index].sizeThatFits(ProposedViewSize(width: width, height: nil)) }
            let next = current.items.isEmpty ? size.width : current.width + spacing + size.width
            if next > width && !current.items.isEmpty {
                rows.append(current)
                current = ([(index, size)], size.width, size.height)
            } else {
                current = (current.items + [(index, size)], next, max(current.height, size.height))
            }
        }
        if !current.items.isEmpty { rows.append(current) }
        return rows
    }
}
