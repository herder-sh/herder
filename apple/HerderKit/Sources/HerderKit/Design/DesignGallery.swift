import SwiftUI

/// Every token and component of the design system on one page, as screens use them: the
/// reference `DESIGN.md` points at, and what `DesignGalleryScreenshotTests` draws in light and
/// dark at a Mac's and an iPhone's width. `compact` lays it out for an iPhone's width.
struct DesignGallery: View {
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p40) {
            intro
            GallerySection("Colour", note: "Neutral surfaces a step apart, 1 pt borders, three text levels. Colour is spent on meaning only.") {
                colours
            }
            GallerySection("Type", note: "The system font. Mono only for ids, versions, paths and code.") { type }
            GallerySection("Space, radius, elevation", note: "A 4 pt grid. Elevation is a 1 pt border, not a shadow.") { layout }
            GallerySection("Buttons", note: "One primary per view. Sizes by controlSize: sm in rows, md in headers and forms, lg full width.") {
                buttons
            }
            GallerySection("Badges and scope", note: "Badges state facts. A scope tag tells apart things that look alike but live in different places.") {
                badges
            }
            GallerySection("Headers", note: "The page header says what is true now; a section header counts what it holds.") { headers }
            GallerySection("Data table", note: "Sortable columns, hairline rows, hover on rows that act, a trailing menu, one line per cell.") {
                table
            }
            GallerySection("Rows and key/value list", note: "A short list of objects as rows in a group; facts as keys and values.") { rows }
            GallerySection("Callouts", note: "Inline, above what they concern. Warnings and dangers carry their fix.") { callouts }
            GallerySection("Form fields", note: "Label, control, then help or the error in its place.") { forms }
            GallerySection("Empty state", note: "What would be here, how it gets here, and the one action that adds the first.") { empty }
            GallerySection("Menus", note: "A ⋯ menu for an object's other actions, destructive ones last; a value menu for a filter.") { menus }
            GallerySection("Destructive confirmation", note: "The object, where it goes from, what that reaches, what else is lost, whether it can be undone.") {
                confirmations
            }
        }
        .padding(compact ? Space.p16 : Space.p40)
        .frame(maxWidth: .infinity, alignment: .leading)
        .layer(.canvas)
    }

    // MARK: Intro

    private var intro: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            HStack(spacing: Space.p8) {
                Text("herder design system").font(Theme.page).foregroundStyle(Theme.text)
                Badge("DS.1", tone: .info)
            }
            Text("Calm, minimal screens: one obvious primary action, detail behind disclosure, and removals that name the object, its scope and the consequence.")
                .font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 640, alignment: .leading)
        }
    }

    // MARK: Tokens

    private var colours: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            SwatchRow(title: "Surfaces", swatches: [
                ("canvas", Theme.canvas), ("pane", Theme.pane), ("card", Theme.card),
                ("sheet", Theme.sheet), ("cardInSheet", Theme.cardInSheet), ("raised", Theme.raised),
            ])
            SwatchRow(title: "Borders and text", swatches: [
                ("stroke", Theme.stroke), ("strokeStrong", Theme.strokeStrong),
                ("text", Theme.text), ("secondary", Theme.secondary), ("tertiary", Theme.tertiary),
            ])
            SwatchRow(title: "Accent", swatches: [
                ("accent", Theme.accent), ("accentSubtle", Theme.accentSubtle), ("accentBorder", Theme.accentBorder),
            ])
            SwatchRow(title: "Status", swatches: [
                ("attention", Theme.attention), ("success", Theme.success), ("failure", Theme.failure),
                ("running", Theme.running), ("waiting", Theme.waiting), ("idle", Theme.idle),
                ("merged", Theme.merged), ("limit", Theme.limit), ("child", Theme.child),
            ])
            SwatchRow(title: "Danger", swatches: [
                ("danger", Theme.danger), ("dangerSubtle", Theme.dangerSubtle),
                ("dangerBorder", Theme.dangerBorder), ("dangerStrong", Theme.dangerStrong),
            ])
        }
    }

    private var type: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            TypeSample(name: "page", font: Theme.page, text: "Providers")
            TypeSample(name: "heading", font: Theme.heading, text: "Remove Claude login?")
            TypeSample(name: "title", font: Theme.title, text: "Accounts")
            TypeSample(name: "label", font: Theme.label, text: "Endpoint")
            TypeSample(name: "body", font: Theme.body, text: "Rotates to another account when this one runs out.")
            TypeSample(name: "meta", font: Theme.meta, text: "3 min. ago · 2 sessions", color: Theme.tertiary)
            TypeSample(name: "caption", font: Theme.caption, text: "SESSION LEFT", color: Theme.tertiary)
            TypeSample(name: "mono", font: Theme.mono, text: "claude-ops · 2.1.310", color: Theme.secondary)
        }
    }

    private var layout: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            FlowLayout(spacing: Space.p16, lineSpacing: Space.p12) {
                ForEach([("p4", Space.p4), ("p8", Space.p8), ("p12", Space.p12), ("p16", Space.p16),
                         ("p24", Space.p24), ("p32", Space.p32), ("p48", Space.p48)], id: \.0) { step in
                    VStack(alignment: .leading, spacing: Space.p4) {
                        Rectangle().fill(Theme.accent.opacity(0.55)).frame(width: step.1, height: 12)
                        Text(step.0).font(Theme.monoSmall).foregroundStyle(Theme.tertiary)
                    }
                }
            }
            FlowLayout(spacing: Space.p16, lineSpacing: Space.p12) {
                ForEach([("xs", Radius.xs), ("sm", Radius.sm), ("md", Radius.md), ("lg", Radius.lg), ("xl", Radius.xl)], id: \.0) { radius in
                    VStack(alignment: .leading, spacing: Space.p4) {
                        Color.clear.frame(width: 48, height: 32).surface(radius: radius.1)
                        Text("\(radius.0) \(Int(radius.1))").font(Theme.monoSmall).foregroundStyle(Theme.tertiary)
                    }
                }
                VStack(alignment: .leading, spacing: Space.p4) {
                    Color.clear.frame(width: 72, height: 32).surface()
                    Text("surface()").font(Theme.monoSmall).foregroundStyle(Theme.tertiary)
                }
                VStack(alignment: .leading, spacing: Space.p4) {
                    Color.clear.frame(width: 72, height: 32).surface().floating()
                    Text("floating()").font(Theme.monoSmall).foregroundStyle(Theme.tertiary)
                }
            }
        }
    }

    // MARK: Components

    private var buttons: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            ForEach([(ControlSize.small, "sm"), (ControlSize.regular, "md")], id: \.1) { size in
                FlowLayout(spacing: Space.p8, lineSpacing: Space.p8) {
                    Text(size.1).font(Theme.monoSmall).foregroundStyle(Theme.tertiary).frame(width: 24, alignment: .leading)
                    Button("Add Account", systemImage: "plus") {}.buttonStyle(.primary)
                    Button("Edit…") {}.buttonStyle(.secondary)
                    Button("Skip") {}.buttonStyle(.ghost)
                    Button("Remove…") {}.buttonStyle(.danger)
                    Button("Disabled") {}.buttonStyle(.secondary).disabled(true)
                }
                .controlSize(size.0)
            }
            HStack(spacing: Space.p8) {
                Text("lg").font(Theme.monoSmall).foregroundStyle(Theme.tertiary).frame(width: 24, alignment: .leading)
                Button {} label: { Text("Allow").frame(maxWidth: .infinity) }.buttonStyle(.primary)
                Button {} label: { Text("Deny").frame(maxWidth: .infinity) }.buttonStyle(.secondary)
            }
            .controlSize(.large)
            .frame(maxWidth: 420)
            HStack(spacing: Space.p8) {
                Text("icon").font(Theme.monoSmall).foregroundStyle(Theme.tertiary).frame(width: 24, alignment: .leading)
                IconButton(symbol: "arrow.clockwise", help: "Refresh") {}
                IconButton(symbol: "square.and.arrow.up", help: "Share", bordered: true) {}
                IconButton(symbol: "trash", help: "Delete", role: .destructive) {}
                IconButton(symbol: "xmark", help: "Close") {}.controlSize(.small)
                Button("Remove from trash-can-01") {}.buttonStyle(.dangerSolid)
            }
        }
    }

    private var badges: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            FlowLayout(spacing: Space.p6, lineSpacing: Space.p8) {
                Badge("Fallback")
                Badge("Owner", tone: .success)
                Badge("Info", tone: .info)
                Badge("Signed out", tone: .warning)
                Badge("Offline", tone: .danger)
                Badge("Merged", symbol: "arrow.triangle.merge", tone: .custom(Theme.merged))
                Badge("Connected · 38 ms", tone: .success, dot: true)
                Badge("Needs sign-in", tone: .warning, dot: true)
                Badge("Updating", tone: .info, dot: true)
            }
            // The incident: one email, two places.
            SettingsGroup {
                DataRow(title: "ops@example.com", subtitle: "Claude · hub login", titleTruncation: .middle) {
                    ProviderMark(provider: "claude", size: 16)
                } accessories: {
                    ScopeTag(.hub("studio"))
                }
                RowDivider()
                DataRow(title: "ops@example.com", subtitle: "Claude · machine login", titleTruncation: .middle) {
                    ProviderMark(provider: "claude", size: 16)
                } accessories: {
                    ScopeTag(.machine("trash-can-01"))
                }
                RowDivider()
                DataRow(title: "MacBook Pro", subtitle: "Signed in 2 days ago") {
                    Image(systemName: "laptopcomputer").foregroundStyle(Theme.secondary)
                } accessories: {
                    ScopeTag(.device)
                }
                RowDivider()
                DataRow(title: "sam@example.com", subtitle: "A person a bot answers") {
                    Image(systemName: "person").foregroundStyle(Theme.secondary)
                } accessories: {
                    ScopeTag(.bot("trash-can", machine: "studio"))
                }
            }
        }
    }

    private var headers: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            PageHeader(title: "Providers", status: "5 accounts · 1 needs sign-in") {
                PaneButton(title: "Update All", symbol: "arrow.down.circle") {}
                PaneButton(title: "Add Account", symbol: "plus", prominent: true) {}
            }
            .environment(\.pageMargin, 0)
            .surface()
            VStack(alignment: .leading, spacing: Space.p12) {
                SectionHeader(title: "Accounts", count: 3) {
                    Button("Add…", systemImage: "plus") {}.buttonStyle(.ghost)
                }
                SectionHeader("Needs you", count: 1)
            }
        }
    }

    private var table: some View {
        SortableTable("gallery.logins", rows: GalleryLogin.samples, sortedBy: TableSort(column: "Session left", ascending: false),
                      columns: compact ? GalleryLogin.compactColumns : GalleryLogin.columns, open: { _ in }) { _ in
            Button("Rename…", systemImage: "pencil") {}
            Divider()
            Button("Remove…", systemImage: "trash", role: .destructive) {}
        }
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            SettingsGroup {
                DataRow(title: "work@example.com", subtitle: "Claude · on 3 machines", open: {}) {
                    ProviderMark(provider: "claude", size: 16)
                } accessories: {
                    Badge("Fallback")
                }
                RowDivider()
                DataRow(title: "studio", subtitle: "Hub · 4 machines") {
                    Badge("Connected", tone: .success, dot: true)
                } menu: {
                    Button("Open") {}
                }
            }
            KeyValueList {
                KeyValueRow("Host id", "h-3f9a2c7e-41d0-4b8e-9a7d-2f8c5e1b0a63", mono: true, copyable: true)
                KeyValueRow("Version", "0.21.0", mono: true)
                KeyValueRow("Owner", "")
                KeyValueRow(key: "Scope") { ScopeTag(.hub("studio")) }
            }
            .padding(Space.p16)
            .surface()
        }
    }

    private var callouts: some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            Callout(.info, title: "Sessions move to another login when this one runs out",
                    message: "herder never switches accounts before a limit is hit.")
            Callout(tone: .warning, title: "ops@example.com is signed out on trash-can-01",
                    message: "2 sessions are waiting.") {
                Button("Sign In Again") {}.buttonStyle(.primary)
            }
            Callout(tone: .danger, title: "trash-can-01 can’t be reached", message: "Last seen 12 min. ago.") {
                Button("Retry") {}.buttonStyle(.secondary)
            }
            Callout(.success, title: "All 3 machines are up to date")
        }
    }

    private var forms: some View {
        let fields = Group {
            FormField(label: "Name", help: "Shown on every device.") {
                TextInput(placeholder: "trash-can-01", text: .constant("trash-can-01"))
            }
            FormField(label: "Endpoint", error: "Not a URL. Start with https://") {
                TextInput(placeholder: "https://", text: .constant("api.example"), mono: true)
            }
            FormField(label: "Label", help: "Blank uses the email.", optional: true) {
                TextInput(placeholder: "Display label", text: .constant(""))
            }
        }
        return Group {
            if compact {
                VStack(alignment: .leading, spacing: Space.p16) { fields }
            } else {
                HStack(alignment: .top, spacing: Space.p16) { fields }
            }
        }
    }

    private var empty: some View {
        EmptyState(symbol: "person.badge.key", title: "No accounts yet",
                   message: "Add a Claude, Codex or Gemini login to run sessions on your machines.") {
            Button("Add Account", systemImage: "plus") {}.buttonStyle(.primary)
        }
        .surface()
    }

    private var menus: some View {
        HStack(spacing: Space.p12) {
            MoreMenu(help: "Actions for ops@example.com") {
                Button("Rename…", systemImage: "pencil") {}
                Divider()
                Button("Remove from Hub…", systemImage: "trash", role: .destructive) {}
            }
            ValueMenu(title: "Period", selection: .constant("week"), label: "This week") {
                Text("Today").tag("today")
                Text("This week").tag("week")
            }
        }
    }

    private var confirmations: some View {
        let hub = DestructiveAction(
            verb: "Remove", object: "Claude login", identity: "ops@example.com",
            scope: .hub("studio"),
            consequences: ["Sessions using it move to the hub’s other logins."],
            recovery: nil,
            irreversible: "The sign-in is deleted. To use ops@example.com again, someone has to sign in to Claude again.") { nil }
        let machine = DestructiveAction(
            verb: "Remove", object: "Claude login", identity: "ops@example.com",
            scope: .machine("trash-can-01"),
            recovery: "Its sign-in stays on trash-can-01: add the login there again and it is signed in at once.") { nil }
        let pair = Group {
            DestructiveConfirmation(action: hub).surface(radius: Radius.xl).frame(maxWidth: 480)
            DestructiveConfirmation(action: machine).surface(radius: Radius.xl).frame(maxWidth: 480)
        }
        return Group {
            if compact {
                VStack(alignment: .leading, spacing: Space.p16) { pair }
            } else {
                HStack(alignment: .top, spacing: Space.p16) { pair }
            }
        }
    }
}

/// A part of the gallery: its title, what it shows, then the samples, under a hairline.
private struct GallerySection<Content: View>: View {
    let title: String
    let note: String
    @ViewBuilder var content: Content

    init(_ title: String, note: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.note = note
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            Rectangle().fill(Theme.stroke).frame(height: 1)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(title).font(Theme.heading).foregroundStyle(Theme.text)
                Text(note).font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            content
        }
    }
}

private struct SwatchRow: View {
    let title: String
    let swatches: [(String, Color)]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text(title).font(Theme.label).foregroundStyle(Theme.secondary)
            FlowLayout(spacing: Space.p12, lineSpacing: Space.p12) {
                ForEach(swatches, id: \.0) { swatch in
                    VStack(alignment: .leading, spacing: Space.p6) {
                        RoundedRectangle(cornerRadius: Radius.md).fill(swatch.1)
                            .overlay(RoundedRectangle(cornerRadius: Radius.md).strokeBorder(Theme.stroke))
                            .frame(width: 96, height: 44)
                        Text(swatch.0).font(Theme.monoSmall).foregroundStyle(Theme.secondary)
                    }
                }
            }
        }
    }
}

private struct TypeSample: View {
    let name: String
    let font: Font
    let text: String
    var color = Theme.text

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p16) {
            Text(name).font(Theme.monoSmall).foregroundStyle(Theme.tertiary).frame(width: 64, alignment: .leading)
            Text(text).font(font).foregroundStyle(color).lineLimit(1)
        }
    }
}

private struct GalleryLogin: Identifiable {
    let id: String
    let provider: String
    let scope: Scope
    let left: Double
    let used: Date

    static let samples = [
        GalleryLogin(id: "ops@example.com", provider: "claude", scope: .hub("studio"), left: 0.62, used: .now.addingTimeInterval(-190)),
        GalleryLogin(id: "ops@example.com ", provider: "claude", scope: .machine("trash-can-01"), left: 0.18, used: .now.addingTimeInterval(-4000)),
        GalleryLogin(id: "release-automation-bot@infrastructure.example.com", provider: "codex", scope: .machine("work-mbp"),
                     left: 0.91, used: .now.addingTimeInterval(-90000)),
    ]

    static var columns: [SortableColumn<GalleryLogin>] { [
        SortableColumn("Login", truncation: .middle, value: \.id) { login in
            HStack(spacing: Space.p8) {
                ProviderMark(provider: login.provider, size: 14)
                Text(login.id.trimmingCharacters(in: .whitespaces)).truncationMode(.middle)
            }
        },
        SortableColumn("Scope", width: 150) { ScopeTag($0.scope) },
        SortableColumn("Session left", width: 110, value: \.left) { UsageBar(percent: (1 - $0.left) * 100).frame(width: 80) },
        SortableColumn("Last used", width: 96, alignment: .trailing, value: \.used) {
            RelativeTime(date: $0.used).font(Theme.meta).foregroundStyle(Theme.secondary)
        },
    ] }

    static var compactColumns: [SortableColumn<GalleryLogin>] { [
        SortableColumn("Login", truncation: .middle, value: \.id) { Text($0.id.trimmingCharacters(in: .whitespaces)) },
        SortableColumn("Scope", width: 130) { ScopeTag($0.scope) },
    ] }
}

#Preview("DesignGallery") {
    ScrollView { DesignGallery() }.frame(width: 1100, height: 900)
}
