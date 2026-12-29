import SwiftUI

/// A page's header: its title, a live status sentence built from the page's state ("9 open ·
/// 3 working"), then the page's actions, the main one `prominent`, centred on the title's line.
/// The header says what is true now; what a page is for goes in its empty state or an ⓘ, never
/// under the title.
struct PageHeader<Actions: View>: View {
    let title: String
    var status = ""
    /// The status for a narrow pane, where the whole one would not fit on its line ("1 needs
    /// you · 238 tasks"): it stands for the state too.
    var shortStatus: String?
    /// A project's rolled-up state, before the status.
    var state: SessionState?
    /// A project's tile before the title.
    var icon: ProjectIcon?
    /// Makes the title a menu of the app's sections and projects.
    var switcher: Switcher?
    /// A quiet aside after the status ("· devbox offline"), its detail on hover or tap.
    var note: HeaderNote?
    @ViewBuilder var actions: Actions
    /// The width given the header between its margins, 0 before its first layout.
    @State private var width: CGFloat = 0
    /// The actions' width with their labels.
    @State private var labelled: CGFloat = 0
    @Environment(\.pageMargin) private var margin
    /// In the touch layout a long title wraps to a second line, no more, rather than being cut;
    /// a `switcher`'s keeps to one.
    @Environment(\.touchLayout) private var touch

    /// Below this width the actions are icons, their titles in tooltips.
    static var narrowWidth: CGFloat { 480 }
    /// The room a wider header's actions leave the title and status, before their labels go too.
    static var titleRoom: CGFloat { 200 }

    private var narrow: Bool { width > 0 && width + 2 * margin < Self.narrowWidth }
    /// The gap between the actions: none between icons in the touch layout, where their hit areas
    /// hold them apart already.
    private var actionGap: CGFloat { touch && compact ? 0 : HeaderControl.spacing }
    /// The icon's tile and the gap after it.
    private var iconRoom: CGFloat { icon.map { $0.size + 12 } ?? 0 }
    /// Whether the actions are icons: always in a narrow header, and in a wider one where their
    /// labels would leave the title less than `titleRoom`. 24 is the row's gaps.
    private var compact: Bool {
        narrow || (width > 0 && labelled > width - iconRoom - 24 - Self.titleRoom)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Measures the width the header is given, or its own while its labels run over. So
            // nothing in the row may hold `titleRoom` open: the width would then always have
            // room for the labels, and a narrow header would never drop them.
            Color.clear.frame(height: 0)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            HStack(alignment: .titleLine, spacing: 8) {
                if let icon { icon.padding(.trailing, 4) }
                if narrow {
                    titleView
                } else {
                    // The status follows the title on its line, else takes the line under it.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) { titleView; statusView(status) }.fixedSize()
                        VStack(alignment: .leading, spacing: 2) { titleView; statusLine }
                    }
                }
                Spacer(minLength: 8)
                // The actions take their room before the title, so a label never wraps. One copy
                // shows at every width, as a `ViewThatFits` would close the Activity popover when
                // it changed copies; a hidden one says how wide the labels are.
                HStack(spacing: actionGap) { actions }
                    .environment(\.compactActions, compact)
                    .background {
                        if !narrow {
                            HStack(spacing: HeaderControl.spacing) { actions }
                                .environment(\.compactActions, false)
                                .fixedSize()
                                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { labelled = $0 }
                                .hidden()
                        }
                    }
                    .layoutPriority(1)
            }
            // A narrow header's status has the whole width, under the actions too: beside them
            // it had a few letters' room.
            if narrow { statusLine.padding(.leading, iconRoom) }
        }
        .padding(.horizontal, margin)
        .padding(.vertical, 8)
        .frame(minHeight: Theme.headerHeight)
    }

    /// The status on a line of its own: whole, else shortened, else cut with an ellipsis. A page
    /// with no short one wraps it between words instead.
    private var statusLine: some View {
        ViewThatFits(in: .horizontal) {
            statusView(status).fixedSize()
            if let shortStatus {
                statusView(shortStatus, short: true).lineLimit(1)
            } else {
                statusView(status).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// The state's glyph, then its label unless the status is `short`, then `status`.
    @ViewBuilder private func statusView(_ status: String, short: Bool = false) -> some View {
        if state != nil || !status.isEmpty {
            HStack(spacing: 4) {
                if let state {
                    StatusGlyph(state: state, size: 7, pulses: false)
                    if !short { Text(status.isEmpty ? state.label : "\(state.label) ·") }
                }
                if !status.isEmpty { Text(status) }
                if let note {
                    Text("·").accessibilityHidden(true)
                    HeaderNoteView(note: note)
                }
            }
            .font(Theme.body).foregroundStyle(Theme.secondary)
        }
    }

    private var name: some View {
        Text(title).font(Theme.page).foregroundStyle(Theme.text).lineLimit(1).titleLine()
    }

    @ViewBuilder private var titleView: some View {
        if let switcher {
            Menu {
                switcher.items
            } label: {
                // A name that must be cut takes the chevron's room too.
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 6) {
                        name
                        Image(systemName: "chevron.down").font(.footnote.weight(.bold)).foregroundStyle(Theme.secondary)
                    }
                    name
                }
                .contentShape(.rect)
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            // A long project name is cut rather than run under the actions.
            .fixedSize(horizontal: false, vertical: true)
            .help("Switch section or project")
        } else {
            Text(title).font(Theme.page).foregroundStyle(Theme.text).lineLimit(touch ? 2 : 1).titleLine()
        }
    }
}

/// A quiet aside in a page's header: a few words, and the sentence that explains them.
struct HeaderNote: Equatable {
    let text: String
    let detail: String
}

/// A `HeaderNote` in secondary text: its detail is the tooltip, and a tap shows it in a popover.
struct HeaderNoteView: View {
    let note: HeaderNote
    @State private var explaining = false

    var body: some View {
        Button { explaining.toggle() } label: { Text(note.text) }
            .buttonStyle(.plain)
            .font(Theme.body)
            .foregroundStyle(Theme.secondary)
            .help(note.detail)
            .accessibilityHint(note.detail)
            .popover(isPresented: $explaining) {
                Text(note.detail)
                    .font(Theme.body)
                    .foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(width: 280, alignment: .leading)
                    .padding(Space.p16)
                    .presentationCompactAdaptation(.popover)
            }
    }
}

extension EnvironmentValues {
    /// Whether a page header's actions show as icons alone, where their labels don't fit.
    @Entry var compactActions = false
}

#Preview("PageHeader") {
    VStack(spacing: 0) {
        PageHeader(title: "Board", status: "9 open · 3 working") {
            PaneButton(title: "New session", symbol: "plus", prominent: true) {}
        }
        PageHeader(title: "Providers", status: "5 accounts · 1 needs sign-in · 3 updates") {
            PaneButton(title: "Update all (3)", symbol: "arrow.down.circle") {}
            PaneButton(title: "Add account", symbol: "plus", prominent: true) {}
        }
    }
    .frame(width: 760)
    .background(.ground)
}
