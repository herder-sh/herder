import SwiftUI

/// A table's sort: a column by its title, and which way.
struct TableSort: Equatable {
    var column: String
    var ascending = true

    /// The sort after a click on `column`'s header: the other way on the sorted column, else
    /// that column ascending.
    func toggled(_ column: String) -> TableSort {
        column == self.column ? TableSort(column: column, ascending: !ascending) : TableSort(column: column)
    }

    /// How a device keeps it: "Session left|desc".
    var stored: String { "\(column)|\(ascending ? "asc" : "desc")" }

    init(column: String, ascending: Bool = true) {
        self.column = column
        self.ascending = ascending
    }

    init?(stored: String) {
        guard let bar = stored.lastIndex(of: "|"), ["asc", "desc"].contains(stored[stored.index(after: bar)...])
        else { return nil }
        self.init(column: String(stored[..<bar]), ascending: stored.hasSuffix("|asc"))
    }
}

/// A column of a `SortableTable`: its title, its cell, and the value it sorts by, if it sorts.
struct SortableColumn<Row> {
    let title: String
    /// Its fixed width; nil shares out the room the fixed ones leave.
    var width: CGFloat?
    var alignment: Alignment = .leading
    /// Where its text is cut when it does not fit: at the end for names and prose, in the
    /// middle for ids, paths and emails, so both ends stay.
    var truncation = Text.TruncationMode.tail
    let less: ((Row, Row) -> Bool)?
    let cell: (Row) -> AnyView

    init<Value: Comparable, Cell: View>(
        _ title: String, width: CGFloat? = nil, alignment: Alignment = .leading,
        truncation: Text.TruncationMode = .tail,
        value: @escaping (Row) -> Value, @ViewBuilder cell: @escaping (Row) -> Cell
    ) {
        self.init(title, width: width, alignment: alignment, truncation: truncation,
                  less: { value($0) < value($1) }, cell: cell)
    }

    /// Sorts text as Finder does: case-insensitive, numbers by value.
    init<Cell: View>(
        _ title: String, width: CGFloat? = nil, alignment: Alignment = .leading,
        truncation: Text.TruncationMode = .tail,
        value: @escaping (Row) -> String, @ViewBuilder cell: @escaping (Row) -> Cell
    ) {
        self.init(title, width: width, alignment: alignment, truncation: truncation,
                  less: { value($0).localizedStandardCompare(value($1)) == .orderedAscending }, cell: cell)
    }

    /// A column that does not sort.
    init<Cell: View>(
        _ title: String, width: CGFloat? = nil, alignment: Alignment = .leading,
        truncation: Text.TruncationMode = .tail, @ViewBuilder cell: @escaping (Row) -> Cell
    ) {
        self.init(title, width: width, alignment: alignment, truncation: truncation, less: nil, cell: cell)
    }

    private init<Cell: View>(
        _ title: String, width: CGFloat?, alignment: Alignment, truncation: Text.TruncationMode,
        less: ((Row, Row) -> Bool)?, cell: @escaping (Row) -> Cell
    ) {
        self.title = title
        self.width = width
        self.alignment = alignment
        self.truncation = truncation
        self.less = less
        self.cell = { AnyView(cell($0)) }
    }
}

/// A collection as a table, for anything over about four items of one kind: a header whose
/// columns sort on a click, with an arrow on the sorted one, then rows split by hairlines, its
/// first column on the page's content edge. Each device keeps each table's sort, under its
/// `id`. `open` makes a row a button that opens its object, identified as "<id>.<row's id>";
/// `menu` gives each row a trailing `MoreMenu` of its other actions. A row lights up under the
/// pointer when it does either.
///
/// Truncation: every cell is one line. Names cut at their end; give id, path and email columns
/// `truncation: .middle`. Numbers align `.trailing` with `monospacedDigit()`. A table narrower
/// than its columns scrolls sideways rather than squeezing them.
struct SortableTable<Row: Identifiable>: View {
    let id: String
    let rows: [Row]
    let columns: [SortableColumn<Row>]
    var open: ((Row) -> Void)?
    var menu: ((Row) -> AnyView)?
    private let initial: TableSort
    @AppStorage private var stored: String
    @State private var hovered: Row.ID?

    init(_ id: String, rows: [Row], sortedBy initial: TableSort, columns: [SortableColumn<Row>],
         open: ((Row) -> Void)? = nil) {
        self.id = id
        self.rows = rows
        self.columns = columns
        self.open = open
        self.initial = initial
        _stored = AppStorage(wrappedValue: initial.stored, "table.\(id).sort")
    }

    init<Items: View>(_ id: String, rows: [Row], sortedBy initial: TableSort, columns: [SortableColumn<Row>],
                      open: ((Row) -> Void)? = nil, @ViewBuilder menu: @escaping (Row) -> Items) {
        self.init(id, rows: rows, sortedBy: initial, columns: columns, open: open)
        self.menu = { row in AnyView(MoreMenu(help: "Actions") { menu(row) }) }
    }

    /// The width of the trailing menu column.
    static var menuWidth: CGFloat { ControlHeight.sm }

    private var sort: TableSort {
        TableSort(stored: stored).flatMap { sort in
            columns.contains { $0.title == sort.column && $0.less != nil } ? sort : nil
        } ?? initial
    }

    /// The least room a column without a fixed width gets.
    static var flexibleMinimum: CGFloat { 140 }

    /// The fixed columns, the least for each other one, and the room between them.
    static func minimumWidth(_ columns: [SortableColumn<Row>]) -> CGFloat {
        columns.map { $0.width ?? flexibleMinimum }.reduce(0, +) + Theme.cellPadding * CGFloat(max(columns.count - 1, 0))
    }

    var body: some View {
        let minimum = Self.minimumWidth(columns) + (menu == nil ? 0 : Self.menuWidth + Theme.cellPadding)
        // Narrower than its columns, as on an iPhone, the table scrolls sideways rather than
        // squeezing its name column away and pushing the page past the screen's edges.
        ViewThatFits(in: .horizontal) {
            table.frame(minWidth: minimum, idealWidth: minimum, maxWidth: .infinity)
            SidewaysScroll { table.frame(width: minimum) }
        }
    }

    private var table: some View {
        let sort = sort
        return VStack(spacing: 0) {
            header(sort)
            LazyVStack(spacing: 0) {
                ForEach(Self.sorted(rows, columns, by: sort)) { row in
                    line(row)
                }
            }
        }
    }

    /// `rows` in `sort`'s order; as given when its column does not sort. Equal rows keep their
    /// order.
    static func sorted(_ rows: [Row], _ columns: [SortableColumn<Row>], by sort: TableSort) -> [Row] {
        guard let less = columns.first(where: { $0.title == sort.column })?.less else { return rows }
        return rows.sorted { sort.ascending ? less($0, $1) : less($1, $0) }
    }

    private func header(_ sort: TableSort) -> some View {
        HStack(spacing: Theme.cellPadding) {
            ForEach(columns.indices, id: \.self) { index in
                let column = columns[index]
                let sorted = column.title == sort.column
                Group {
                    if column.less != nil {
                        Button { stored = sort.toggled(column.title).stored } label: {
                            HStack(spacing: 3) {
                                Text(column.title)
                                if sorted {
                                    Image(systemName: sort.ascending ? "arrow.up" : "arrow.down")
                                        .font(.caption2.weight(.bold)).foregroundStyle(Theme.secondary)
                                }
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .help("Sort by \(column.title)")
                    } else {
                        Text(column.title)
                    }
                }
                .font(Theme.caption)
                .foregroundStyle(sorted ? Theme.secondary : Theme.tertiary)
                .lineLimit(1)
                .cell(column)
            }
            if menu != nil { Color.clear.frame(width: Self.menuWidth, height: 1) }
        }
        .padding(.vertical, Space.p8)
        .overlay(alignment: .bottom) { Hairline() }
    }

    private func line(_ row: Row) -> some View {
        let cells = HStack(spacing: Theme.cellPadding) {
            ForEach(columns.indices, id: \.self) { index in
                columns[index].cell(row)
                    .lineLimit(1)
                    .truncationMode(columns[index].truncation)
                    .cell(columns[index])
            }
        }
        .contentShape(.rect)
        // The menu sits beside the row's button, not in it, so each takes its own clicks.
        return HStack(spacing: Theme.cellPadding) {
            if let open {
                Button { open(row) } label: { cells }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("\(id).\(row.id)")
            } else {
                cells
            }
            if let menu {
                menu(row).controlSize(.small).frame(width: Self.menuWidth)
            }
        }
        .font(Theme.body)
        .foregroundStyle(Theme.text)
        .padding(.vertical, Space.p8)
        .frame(minHeight: Theme.rowHeight)
        // Only a row that does something lights up under the pointer; the fill reaches past
        // the content edge, which stays on the page's.
        .background(
            ((open != nil || menu != nil) && hovered == row.id ? Theme.hover : .clear)
                .clipShape(.rect(cornerRadius: Radius.sm))
                .padding(.horizontal, -Theme.cellPadding / 2))
        .overlay(alignment: .bottom) { Hairline() }
        .onHover { inside in
            if inside { hovered = row.id } else if hovered == row.id { hovered = nil }
        }
    }
}

/// The hairline between rows.
private struct Hairline: View {
    var body: some View { Rectangle().fill(Theme.stroke).frame(height: 1) }
}

private extension View {
    func cell<Row>(_ column: SortableColumn<Row>) -> some View {
        frame(minWidth: column.width, maxWidth: column.width ?? .infinity, alignment: column.alignment)
    }
}

#Preview("SortableTable") {
    struct Account: Identifiable {
        let id: String
        let machines: Int
        let left: Double
        let cost: Double
    }
    return SortableTable("preview.accounts", rows: [
        Account(id: "work", machines: 3, left: 0.62, cost: 41.2),
        Account(id: "personal", machines: 1, left: 0.18, cost: 7.9),
        Account(id: "team-2", machines: 2, left: 0.91, cost: 18.4),
    ], sortedBy: TableSort(column: "Session left", ascending: false), columns: [
        SortableColumn("Account", value: \.id) { Text($0.id) },
        SortableColumn("Machines", width: 80, alignment: .trailing, value: \.machines) { Text("\($0.machines)") },
        SortableColumn("Session left", width: 110, value: \.left) { UsageBar(percent: (1 - $0.left) * 100) },
        SortableColumn("7 d cost", width: 80, alignment: .trailing, value: \.cost) {
            Text($0.cost, format: .currency(code: "USD")).monospacedDigit()
        },
    ])
    .frame(width: 620)
    .padding()
    .background(Theme.canvas)
}

/// One object as a row, for a short list of objects of mixed kinds or with more to say than a
/// table's cells (accounts, logins, devices): a leading mark, the title with one line of
/// subtitle, trailing `accessories` (badges, a `ScopeTag`, a time), then a `MoreMenu` of its
/// actions, or a chevron when the whole row opens its object. Rows go in a `SettingsGroup`,
/// split by `RowDivider`s.
///
/// Layout: on the Mac, the title and subtitle, then the accessories on the same line. In the
/// touch layout (`touchLayout`, an iPhone's width) the title has the row's whole width and the
/// accessories end the subtitle's line, in every row, the subtitle wrapping in its column; a
/// tag never takes room from a name, and a list's rows share one anatomy.
///
/// Wrapping: the title is a `NameText`. It wraps to a second line between its parts, and a name
/// in it moves whole to the next line; past two lines it cuts at its end (`titleTruncation`).
/// Only a name longer than a whole line breaks at its hyphens, and takes the lines it needs.
/// The subtitle cuts first. Accessories never wrap.
struct DataRow<Leading: View, Accessories: View, Items: View>: View {
    let title: String
    var subtitle = ""
    var titleTruncation = Text.TruncationMode.tail
    var open: (() -> Void)?
    @ViewBuilder var leading: Leading
    @ViewBuilder var accessories: Accessories
    @ViewBuilder var menu: Items
    /// The tone of a dot before the subtitle, for a state it states (`subtitleDot(_:)`).
    private var subtitleTone: Tone?
    /// Words before the subtitle in the warning colour, for why the object needs a look now
    /// (`subtitleWarning(_:)`).
    private var warning: String?
    /// Whether the accessories are figures that take the row's height (`figures()`).
    private var hasFigures = false
    @State private var hovered = false
    @Environment(\.touchLayout) private var touch
    @Environment(\.dynamicTypeSize) private var typeSize

    init(title: String, subtitle: String = "", titleTruncation: Text.TruncationMode = .tail,
         open: (() -> Void)? = nil, @ViewBuilder leading: () -> Leading,
         @ViewBuilder accessories: () -> Accessories, @ViewBuilder menu: () -> Items) {
        self.title = title
        self.subtitle = subtitle
        self.titleTruncation = titleTruncation
        self.open = open
        self.leading = leading()
        self.accessories = accessories()
        self.menu = menu()
    }

    var body: some View {
        HStack(spacing: Space.p12) {
            if let open {
                Button(action: open) { main }.buttonStyle(.plain)
            } else {
                main
            }
            if Items.self != EmptyView.self {
                MoreMenu(help: "Actions for \(title)") { menu }.controlSize(.small)
            }
        }
        .padding(.horizontal, Theme.cellPadding)
        .padding(.vertical, Space.p8)
        .frame(minHeight: hasFigures ? max(Theme.tallRowHeight, Self.figuresHeight)
            : twoLines ? Theme.tallRowHeight : Theme.rowHeight)
        .background(hovered && (open != nil || Items.self != EmptyView.self) ? Theme.hover : .clear)
        .onHover { hovered = $0 }
        .animation(Motion.quick, value: hovered)
    }

    private var hasAccessories: Bool { Accessories.self != EmptyView.self }
    /// A row with figures is at least this tall: a small line with its figure under it.
    private static var figuresHeight: CGFloat { 56 }
    private var twoLines: Bool { !subtitle.isEmpty || (touch && hasAccessories) }

    private var main: some View {
        HStack(spacing: Space.p12) {
            leading
            if touch && !hasFigures {
                // One anatomy for every row of a list: the title, then the subtitle with the
                // accessories at its line's end; the subtitle wraps in its column rather than
                // move them.
                VStack(alignment: .leading, spacing: Space.p2) {
                    titleText
                    if twoLines && typeSize.isAccessibilitySize {
                        // Their own line at the largest sizes: beside the subtitle, a usage
                        // meter and "70% weekly left" ran off an iPhone mini's screen.
                        if !subtitle.isEmpty { subtitleText }
                        if hasAccessories {
                            HStack(spacing: Space.p6) { accessories }
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    } else if twoLines {
                        HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                            subtitleText
                            Spacer(minLength: Space.p8)
                            HStack(spacing: Space.p6) { accessories }.fixedSize()
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                VStack(alignment: .leading, spacing: Space.p2) {
                    titleText
                    if !subtitle.isEmpty { subtitleText }
                }
                .layoutPriority(1)
                Spacer(minLength: Space.p8)
                HStack(spacing: Space.p6) { accessories }.fixedSize()
            }
            if open != nil && Items.self == EmptyView.self {
                Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Theme.tertiary)
            }
        }
        .contentShape(.rect)
    }

    /// The name wraps to a second line between its parts rather than cut, so one identity
    /// reads the same in every row.
    private var titleText: some View {
        NameText(text: title, font: Theme.label, lineLimit: 2).truncationMode(titleTruncation)
    }

    private var subtitleText: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p4) {
            if let subtitleTone {
                // On the text's baseline, raised to the middle of its lowercase letters.
                Circle().fill(subtitleTone.foreground).frame(width: 6, height: 6)
                    .alignmentGuide(.firstTextBaseline) { $0[.bottom] + 1.5 }
                    .accessibilityHidden(true)
            }
            subtitleWords.font(Theme.meta)
                .lineLimit(touch && !hasFigures ? 2 : 1)
                .fixedSize(horizontal: false, vertical: touch)
        }
    }

    /// The subtitle, after the warning's words in their colour.
    private var subtitleWords: Text {
        let rest = Text(subtitle).foregroundStyle(Theme.secondary)
        guard let warning else { return rest }
        // Each warning's words stay on one line ("Low memory", never "Low" and "memory"), and
        // a line breaks after a "·", never before one.
        let lead = Text(warning.replacingOccurrences(of: " ", with: "\u{00A0}")
            .replacingOccurrences(of: "\u{00A0}·\u{00A0}", with: "\u{00A0}· "))
            .foregroundStyle(Theme.attention)
        return subtitle.isEmpty ? lead : Text("\(lead)\(Text("\u{00A0}· ").foregroundStyle(Theme.secondary))\(rest)")
    }

    /// The row with `words` before its subtitle in the warning colour, as plain text, then " · ":
    /// why the object needs a look now ("High load · Local network"). None for `nil`.
    func subtitleWarning(_ words: String?) -> Self {
        var row = self
        row.warning = words
        return row
    }

    /// The row with figures for accessories (a machine's sparklines and counts): they keep the
    /// trailing edge, centred on the row, in the touch layout too, and the row is a little
    /// taller for them. Give each figure a fixed width, so a list's figures line up in columns.
    func figures() -> Self {
        var row = self
        row.hasFigures = true
        return row
    }

    /// The row with a dot of `tone` before its subtitle, the state the subtitle states, as a
    /// `Badge` with `dot` draws one; none for `nil`.
    func subtitleDot(_ tone: Tone?) -> Self {
        var row = self
        row.subtitleTone = tone
        return row
    }
}

extension DataRow where Items == EmptyView {
    init(title: String, subtitle: String = "", titleTruncation: Text.TruncationMode = .tail,
         open: (() -> Void)? = nil, @ViewBuilder leading: () -> Leading, @ViewBuilder accessories: () -> Accessories) {
        self.init(title: title, subtitle: subtitle, titleTruncation: titleTruncation, open: open,
                  leading: leading, accessories: accessories, menu: { EmptyView() })
    }
}

extension DataRow where Leading == EmptyView {
    init(title: String, subtitle: String = "", titleTruncation: Text.TruncationMode = .tail,
         open: (() -> Void)? = nil, @ViewBuilder accessories: () -> Accessories, @ViewBuilder menu: () -> Items) {
        self.init(title: title, subtitle: subtitle, titleTruncation: titleTruncation, open: open,
                  leading: { EmptyView() }, accessories: accessories, menu: menu)
    }
}

extension DataRow where Leading == EmptyView, Items == EmptyView {
    init(title: String, subtitle: String = "", titleTruncation: Text.TruncationMode = .tail,
         open: (() -> Void)? = nil, @ViewBuilder accessories: () -> Accessories) {
        self.init(title: title, subtitle: subtitle, titleTruncation: titleTruncation, open: open,
                  leading: { EmptyView() }, accessories: accessories, menu: { EmptyView() })
    }
}
