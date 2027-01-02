import SwiftUI

/// The design system drawn as real screens, built only from its components: Providers with a
/// hub login and a machine login of one email, the hub login's removal, a session with its
/// composer, and Machines. It is the reference `DESIGN.md` points at, and what
/// `DesignGalleryScreenshotTests` draws in light and dark at a Mac's and an iPhone's width;
/// `compact` lays it out for an iPhone's; `stress` fills it with the longest names it must
/// survive (a 40-character email, a 60-character title, a long path and branch).
struct DesignGallery: View {
    var compact = false
    var stress = false

    private var email: String { stress ? "platform-release-oncall-team@example.com" : "ops@example.com" }
    private var machineName: String { stress ? "build-runner-eu-west-1a-07" : "trash-can-01" }
    private var sessionTitle: String {
        stress ? "Fix the flaky migration test that races the search index job" : "Fix the flaky migration test"
    }
    private var command: String {
        stress ? "cargo test -p herder-store migration -- --test-threads 1 --nocapture" : "cargo test -p herder-store migration"
    }
    private var branch: String { stress ? "fix-migration-race-with-index-rebuild" : "fix-migration-race" }
    private var hubName: String { stress ? "herder-hub-in-the-basement-rack" : "studio" }
    private var path: String { stress ? "~/code/herder-sh/herder/crates/herder-store" : "~/code/app" }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p32) {
            screen("Providers: a hub login and a machine login with one email") {
                providersWindow
            }
            screen("Removing the hub login") {
                if compact { removalSheet } else { removalDialog }
            }
            screen("A session and its composer") {
                GalleryWindow(title: sessionTitle, selected: "Sessions", height: 600, compact: compact, inline: true) {
                    if !compact { Badge("Working", tone: .neutral, dot: true) }
                    MoreMenu(help: "Actions for this session") {
                        Button("Rename…", systemImage: "pencil") {}
                        Divider()
                        Button("Archive", systemImage: "archivebox") {}
                    }
                } content: {
                    session
                }
            }
            screen("Machines") {
                GalleryWindow(title: "Machines", selected: "Machines", height: 720, compact: compact) {
                    // Every page adds the same way: a toolbar + on the iPhone, a labelled button
                    // on the Mac.
                    if compact {
                        IconButton(symbol: "plus", help: "Add machine") {}
                    } else {
                        Button("Add machine", systemImage: "plus") {}.buttonStyle(.primary)
                    }
                } content: {
                    machines
                }
            }
        }
        .padding(compact ? Space.p12 : Space.p32)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.pane)
    }

    /// The Mac's: a sheet on the window, as a confirmation dialog.
    private var removalDialog: some View {
        ZStack(alignment: .top) {
            providersWindow
                .overlay { Color.black.opacity(0.3).clipShape(.rect(cornerRadius: Radius.xl)) }
            DestructiveConfirmation(action: hubRemoval)
                .clipShape(.rect(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(Theme.strokeStrong))
                .floating()
                .padding(.top, Theme.headerHeight)
        }
    }

    /// The iPhone's: a sheet from the bottom edge, with its grabber, over the dimmed screen.
    private var removalSheet: some View {
        ZStack(alignment: .bottom) {
            providersWindow
                .overlay { Color.black.opacity(0.3).clipShape(.rect(cornerRadius: Radius.xl)) }
            VStack(spacing: 0) {
                Capsule().fill(Theme.strokeStrong).frame(width: 36, height: 5).padding(.top, Space.p6)
                DestructiveConfirmation(action: hubRemoval)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .background(Theme.sheet)
            .clipShape(UnevenRoundedRectangle(topLeadingRadius: Radius.xl, topTrailingRadius: Radius.xl))
        }
        .clipShape(.rect(cornerRadius: Radius.xl))
    }

    private var providersWindow: some View {
        GalleryWindow(title: "Providers", selected: "Providers", height: 600, compact: compact) {
            providerActions
        } content: {
            providers
        }
    }

    private func screen<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Text(title).font(Theme.label).foregroundStyle(Theme.secondary)
            content()
        }
    }

    // MARK: Providers

    @ViewBuilder private var providerActions: some View {
        IconButton(symbol: "arrow.clockwise", help: "Refresh usage") {}
        if compact {
            IconButton(symbol: "plus", help: "Add account") {}
        } else {
            Button("Add account", systemImage: "plus") {}.buttonStyle(.primary)
        }
    }

    private var providers: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            Text("herder moves a session to the next account when one runs out. A hub login works on every machine; a machine login only on its own.")
                .font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Space.p4)
            providerSection("Claude", count: 3) {
                DataRow(title: email, subtitle: compact ? "In use" : "Hub login · CLI 2.1.310",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    // On the iPhone the tag says hub or machine; the subtitle says only its state.
                    ScopeTag(.hub(hubName))
                    if !compact {
                        usage(42)
                        status(.success, "In use")
                    }
                } menu: {
                    loginMenu(.hub(hubName))
                }
                RowDivider()
                DataRow(title: email, subtitle: compact ? "Fallback" : "Machine login · CLI 2.1.304",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    ScopeTag(.machine(machineName))
                    if !compact {
                        usage(7)
                        status(.neutral, "Fallback")
                    }
                } menu: {
                    loginMenu(.machine(machineName))
                }
                RowDivider()
                DataRow(title: "sam@example.com", subtitle: compact ? "Signed out" : "Hub login · CLI 2.1.310",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    // Its columns stay where the other rows have them: the tag, the action in the
                    // usage's place, then the state. On the iPhone the action is the menu's first
                    // item, so the row's state keeps its room.
                    ScopeTag(.hub(hubName))
                    if !compact {
                        Button("Sign in again…") {}.buttonStyle(.secondary).controlSize(.small)
                            .frame(width: Self.usageWidth, alignment: .trailing)
                        status(.warning, "Signed out")
                    }
                } menu: {
                    if compact { Button("Sign in again…", systemImage: "person.badge.key") {} }
                    loginMenu(.hub(hubName))
                }
            }
            providerSection("Codex", count: 1) {
                DataRow(title: "dev@example.com", subtitle: compact ? "Ready" : "Machine login · CLI 0.48.0",
                        titleTruncation: .middle, open: nil) {
                    mark("codex")
                } accessories: {
                    ScopeTag(.machine("studio-mac"))
                    if !compact {
                        usage(86)
                        status(.success, "Ready")
                    }
                } menu: {
                    loginMenu(.machine("studio-mac"))
                }
            }
            providerSection("Gemini", count: 0) {
                EmptyRow(text: "No Gemini accounts")
            }
        }
        .frame(maxWidth: Theme.settingsWidth)
        .frame(maxWidth: .infinity)
    }

    private func providerSection<Rows: View>(_ title: String, count: Int, @ViewBuilder rows: () -> Rows) -> some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            // On the iPhone the header's + is the one way to add; on the Mac, Add… adds to
            // this provider.
            SectionHeader(title: title, count: count) {
                if !compact { Button("Add…") {}.buttonStyle(.secondary) }
            }
            .padding(.horizontal, Space.p4)
            SettingsGroup { rows() }
        }
    }

    private func mark(_ provider: String) -> some View {
        ProviderMark(provider: provider, size: 15)
            .frame(width: 28, height: 28)
            .background(Theme.raised, in: .circle)
    }

    private static let usageWidth: CGFloat = 104

    private func usage(_ percent: Double) -> some View {
        HStack(spacing: Space.p6) {
            UsageBar(percent: percent, height: 4).frame(width: 44)
            Text("\(Int(percent))%").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.secondary)
                .frame(width: 30, alignment: .trailing)
        }
        .frame(width: Self.usageWidth, alignment: .trailing)
    }

    private func status(_ tone: Tone, _ text: String) -> some View {
        Badge(text, tone: tone, dot: true).frame(width: 72, alignment: .leading)
    }

    @ViewBuilder private func loginMenu(_ scope: Scope) -> some View {
        Button("Rename…", systemImage: "pencil") {}
        Button("Copy email", systemImage: "doc.on.doc") {}
        Divider()
        Button(scope.isFleetWide ? "Remove from hub…" : "Remove from this machine…", systemImage: "trash", role: .destructive) {}
    }

    private var hubRemoval: DestructiveAction {
        DestructiveAction(
            verb: "Remove", object: "Claude login", identity: email,
            scope: .hub(hubName),
            consequences: ["Sessions using it move to the hub’s other logins."],
            recovery: nil,
            irreversible: "The sign-in is deleted. Someone has to sign in to Claude again to use it.") { nil }
    }

    // MARK: Session

    private var session: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
            // On the iPhone the state goes under the title, which leads the page.
            if compact { Badge("Working", tone: .neutral, dot: true) }
            HStack {
                Spacer(minLength: compact ? Space.p32 : Space.p48)
                Text("The migration test fails about one run in five. Find out why and fix it.")
                    .font(Theme.body).foregroundStyle(Theme.onBubble)
                    .padding(.horizontal, Space.p12)
                    .padding(.vertical, Space.p8)
                    .background(Theme.bubble, in: .rect(cornerRadius: Radius.xl))
            }
            Text("It races the index rebuild: the test reads before `rebuild_index` commits. I made it wait for the rebuild’s event and ran it 200 times without a failure.")
                .font(Theme.body).foregroundStyle(Theme.text)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: Space.p8) {
                Image(systemName: "terminal").foregroundStyle(Theme.tertiary)
                // A command wraps between its words and parts, never cut.
                NameText(text: command, font: Theme.mono, color: Theme.secondary)
                Spacer(minLength: Space.p8)
                Badge("Passed", tone: .success, dot: true)
            }
            .padding(.horizontal, Theme.cellPadding)
            .frame(minHeight: Theme.rowHeight)
            .surface()
            // The approval as the app's request card draws it, with fixture data.
            VStack(alignment: .leading, spacing: 12) {
                RequestCardHeader(question: false, age: "2 min")
                VStack(alignment: .leading, spacing: Space.p4) {
                    Text("Allow git push to origin?").font(Theme.title).foregroundStyle(Theme.text)
                    NameText(text: "Pushes the branch \(branch) from \(path) on \(machineName).",
                             color: Theme.secondary)
                }
                RequestAnswers {
                    ActionButton(title: "Deny", style: .secondary) {}
                    ActionButton(title: "Allow", style: .primary) {}
                }
            }
            .requestCard()
            Spacer(minLength: Space.p8)
            VStack(alignment: .leading, spacing: Space.p12) {
                Text("Reply to claude…").font(Theme.body).foregroundStyle(Theme.tertiary)
                HStack(spacing: Space.p6) {
                    Badge(text: "claude", symbol: "sparkle")
                    Badge(text: machineName, symbol: "desktopcomputer")
                    Spacer(minLength: Space.p8)
                    CircleButton(symbol: "arrow.up", help: "Send") {}
                }
            }
            .padding(Space.p12)
            .surface(radius: Radius.xl)
        }
        .frame(maxWidth: 680, maxHeight: .infinity, alignment: .top)
        .frame(maxWidth: .infinity)
    }

    // MARK: Machines

    private var machines: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            SectionHeader("Hub \(hubName)", count: stress ? 4 : 3).padding(.horizontal, Space.p4)
            SettingsGroup {
                machine(machineName, compact ? "Linux · 4 sessions" : "Linux · herder 0.21.0 · 4 sessions", symbol: "server.rack", tone: .success, state: "Connected")
                RowDivider()
                machine("studio-mac", compact ? "macOS · 2 sessions" : "macOS · herder 0.21.0 · 2 sessions", symbol: "macmini", tone: .success, state: "Connected")
                RowDivider()
                machine("work-mbp", compact ? "macOS · seen 12 min. ago" : "macOS · last seen 12 min. ago", symbol: "laptopcomputer", tone: .danger, state: "Offline")
                if stress {
                    // A name longer than an iPhone's line: it breaks after a hyphen, never cut.
                    RowDivider()
                    machine("terminal-on-build-runner-eu-west-1-very-long-hostname-for-nightly-ci",
                            "Linux · 1 session", symbol: "server.rack", tone: .success, state: "Connected")
                }
            }
            SectionHeader("Connection to \(machineName)").padding(.horizontal, Space.p4).padding(.top, Space.p12)
            SettingsGroup {
                KeyValueList {
                    KeyValueRow("Route", "Tailscale · WebSocket")
                    KeyValueRow("Address", "\(machineName).tailnet.ts.net:7447", mono: true)
                    KeyValueRow("Round trip", "38 ms")
                }
                .padding(Theme.cellPadding)
            }
            SectionHeader("Ways in").padding(.horizontal, Space.p4).padding(.top, Space.p12)
            SettingsGroup {
                DisclosureRow(title: "Tailscale", value: stress ? "Working through the relay in Frankfurt" : "Working",
                              isExpanded: .constant(false)) {
                    Image(systemName: "network").foregroundStyle(Theme.secondary)
                } content: { EmptyView() }
                RowDivider()
                DisclosureRow(title: stress ? "Own VPN on the office WireGuard gateway" : "Own VPN",
                              value: stress ? "Not set up on this machine yet" : "Not set up",
                              isExpanded: .constant(false)) {
                    Image(systemName: "lock.shield").foregroundStyle(Theme.secondary)
                } content: { EmptyView() }
            }
        }
        .frame(maxWidth: Theme.settingsWidth)
        .frame(maxWidth: .infinity)
    }

    private func machine(_ name: String, _ detail: String, symbol: String, tone: Tone, state: String) -> some View {
        DataRow(title: name, subtitle: detail, open: {}) {
            Image(systemName: symbol).font(Theme.body).foregroundStyle(Theme.secondary)
                .frame(width: 28, height: 28)
                .background(Theme.raised, in: .circle)
        } accessories: {
            Badge(state, tone: tone, dot: true)
        }
    }
}

/// A window of the gallery: the Mac's sidebar and toolbar around a page, or an iPhone's screen
/// with its large title when `compact`.
private struct GalleryWindow<Actions: View, Content: View>: View {
    let title: String
    let selected: String
    let height: CGFloat
    let compact: Bool
    /// An object's page on the iPhone: its title inline in the navigation bar, as iOS shows a
    /// pushed page's, rather than large.
    var inline = false
    @ViewBuilder var actions: Actions
    @ViewBuilder var content: Content

    init(title: String, selected: String, height: CGFloat, compact: Bool, inline: Bool = false,
         @ViewBuilder actions: () -> Actions, @ViewBuilder content: () -> Content) {
        self.title = title
        self.selected = selected
        self.height = height
        self.compact = compact
        self.inline = inline
        self.actions = actions()
        self.content = content()
    }

    var body: some View {
        HStack(spacing: 0) {
            if !compact {
                GallerySidebar(selected: selected)
                Rectangle().fill(Theme.stroke).frame(width: 1)
            }
            VStack(alignment: .leading, spacing: 0) {
                if compact && inline {
                    // A pushed page: back and its actions in the navigation bar, and its whole
                    // title, however long, as the page's first line, as Mail shows a message's.
                    HStack(spacing: Space.p8) {
                        Image(systemName: "chevron.left").font(.body.weight(.semibold)).foregroundStyle(Theme.accent)
                        Spacer(minLength: 0)
                        actions
                    }
                    .padding(.horizontal, Space.p16)
                    .frame(minHeight: 44)
                    Text(title)
                        .font(Theme.page)
                        .foregroundStyle(Theme.text)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, Space.p16)
                } else if compact {
                    // A top-level page: the navigation bar holds the actions; the large title
                    // under it has the whole width and wraps to a second line, no more.
                    HStack(spacing: Space.p8) {
                        Spacer(minLength: 0)
                        actions
                    }
                    .padding(.horizontal, Space.p16)
                    .frame(minHeight: 44)
                    Text(title)
                        .font(Font.largeTitle.weight(.bold))
                        .foregroundStyle(Theme.text)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, Space.p16)
                        .padding(.bottom, Space.p8)
                } else {
                    // The title and actions on the content's column, so the title starts where
                    // the groups start and the actions end where they end.
                    HStack(spacing: Space.p8) {
                        Text(title).font(Theme.page).foregroundStyle(Theme.text).lineLimit(1)
                        Spacer(minLength: Space.p8)
                        actions
                    }
                    .frame(maxWidth: Theme.settingsWidth)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, Space.p24)
                    .frame(minHeight: Theme.headerHeight)
                }
                content
                    .padding(.horizontal, compact ? Space.p16 : Space.p24)
                    .padding(.top, Space.p8)
                    .padding(.bottom, Space.p24)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .layer(.canvas)
        }
        .frame(height: compact ? nil : height)
        .fixedSize(horizontal: false, vertical: compact)
        .clipShape(.rect(cornerRadius: Radius.xl))
        .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(Theme.stroke))
    }
}

/// The Mac's sidebar, as the app's: search, its sections with the one shown selected, then
/// Settings at its foot.
private struct GallerySidebar: View {
    let selected: String

    private static let sections = [
        ("Sessions", "text.bubble"), ("Tasks", "checklist"), ("Machines", "desktopcomputer"), ("Providers", "person.2"),
        ("Hub", "point.3.filled.connected.trianglepath.dotted"), ("Bots", "bubble.left.and.bubble.right"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p2) {
            HStack(spacing: Space.p6) {
                Image(systemName: "magnifyingglass")
                Text("Search")
                Spacer(minLength: 0)
            }
            .font(Theme.body)
            .foregroundStyle(Theme.tertiary)
            .padding(.horizontal, Space.p8)
            .frame(height: ControlHeight.md)
            .background(Theme.raised.opacity(0.6), in: .rect(cornerRadius: Radius.sm))
            .padding(.top, Theme.headerHeight - Space.p8)
            .padding(.bottom, Space.p12)
            ForEach(Self.sections, id: \.0) { section in
                item(section.0, symbol: section.1)
            }
            Spacer(minLength: Space.p16)
            item("Settings", symbol: "gearshape")
        }
        .padding(.horizontal, Space.p8)
        .padding(.bottom, Space.p12)
        .frame(width: 200)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Theme.pane)
    }

    private func item(_ title: String, symbol: String) -> some View {
        let on = title == selected
        return HStack(spacing: Space.p8) {
            Image(systemName: symbol)
                .foregroundStyle(on ? Theme.text : Theme.secondary)
                .frame(width: 18)
            Text(title).foregroundStyle(Theme.text)
            Spacer(minLength: 0)
            // What waits on the person: the one red count.
            if title == "Tasks" { CountBadge(count: 2) }
        }
        .font(Theme.body)
        .padding(.horizontal, Space.p8)
        .frame(height: Theme.rowHeight - Space.p6)
        .background(on ? Theme.raised : .clear, in: .rect(cornerRadius: Radius.sm))
    }
}

#Preview("DesignGallery") {
    ScrollView { DesignGallery() }.frame(width: 1100, height: 900)
}
