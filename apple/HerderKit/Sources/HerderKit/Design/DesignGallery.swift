import SwiftUI

/// The design system drawn as real screens, built only from its components: Providers with a
/// hub login and a machine login of one email, the hub login's removal, a session with its
/// composer, and Machines. It is the reference `DESIGN.md` points at, and what
/// `DesignGalleryScreenshotTests` draws in light and dark at a Mac's and an iPhone's width;
/// `compact` lays it out for an iPhone's.
struct DesignGallery: View {
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p32) {
            screen("Providers: a hub login and a machine login with one email") {
                GalleryWindow(title: "Providers", selected: "Providers", height: 600, compact: compact) {
                    providerActions
                } content: {
                    providers
                }
            }
            screen("Removing the hub login") {
                ZStack(alignment: .top) {
                    GalleryWindow(title: "Providers", selected: "Providers", height: 600, compact: compact) {
                        providerActions
                    } content: {
                        providers
                    }
                    .overlay { Color.black.opacity(0.3).clipShape(.rect(cornerRadius: Radius.xl)) }
                    DestructiveConfirmation(action: Self.hubRemoval)
                        .clipShape(.rect(cornerRadius: Radius.xl))
                        .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(Theme.strokeStrong))
                        .floating()
                        .padding(.top, Theme.headerHeight)
                        .padding(.horizontal, compact ? Space.p12 : 0)
                }
            }
            screen("A session and its composer") {
                GalleryWindow(title: "Fix the flaky migration test", selected: "Sessions", height: 600, compact: compact) {
                    Badge("Running", tone: .info, dot: true)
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
                GalleryWindow(title: "Machines", selected: "Machines", height: 380, compact: compact) {
                    Button("Add Machine", systemImage: "plus") {}.buttonStyle(.primary)
                } content: {
                    machines
                }
            }
        }
        .padding(compact ? Space.p12 : Space.p32)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.pane)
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
            Button("Add Account", systemImage: "plus") {}.buttonStyle(.primary)
        }
    }

    private var providers: some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            Text("herder moves a session to the next account when one runs out. A hub login works on every machine; a machine login only on its own.")
                .font(Theme.body).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, Space.p4)
            providerSection("Claude", count: 3) {
                DataRow(title: "ops@example.com", subtitle: compact ? "Hub login · In use" : "Hub login · CLI 2.1.310",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    ScopeTag(.hub("studio"))
                    if !compact {
                        usage(42)
                        status(.success, "In use")
                    }
                } menu: {
                    loginMenu(.hub("studio"))
                }
                RowDivider()
                DataRow(title: "ops@example.com", subtitle: compact ? "Machine login · Fallback" : "Machine login · CLI 2.1.304",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    ScopeTag(.machine("trash-can-01"))
                    if !compact {
                        usage(7)
                        status(.neutral, "Fallback")
                    }
                } menu: {
                    loginMenu(.machine("trash-can-01"))
                }
                RowDivider()
                DataRow(title: "sam@example.com", subtitle: compact ? "Hub login · Signed out" : "Hub login · CLI 2.1.310",
                        titleTruncation: .middle, open: nil) {
                    mark("claude")
                } accessories: {
                    if compact {
                        ScopeTag(.hub("studio"))
                    } else {
                        Badge("Signed out", tone: .warning, dot: true)
                        Button("Sign In Again…") {}.buttonStyle(.secondary).controlSize(.small)
                    }
                } menu: {
                    loginMenu(.hub("studio"))
                }
            }
            providerSection("Codex", count: 1) {
                DataRow(title: "dev@example.com", subtitle: compact ? "Machine login · Ready" : "Machine login · CLI 0.48.0",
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
            SectionHeader(title: title, count: count) {
                Button("Add…") {}.buttonStyle(.secondary)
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

    private func usage(_ percent: Double) -> some View {
        HStack(spacing: Space.p6) {
            UsageBar(percent: percent, height: 4).frame(width: 44)
            Text("\(Int(percent))%").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.secondary)
                .frame(width: 30, alignment: .trailing)
        }
    }

    private func status(_ tone: Tone, _ text: String) -> some View {
        Badge(text, tone: tone, dot: true).frame(width: 72, alignment: .leading)
    }

    @ViewBuilder private func loginMenu(_ scope: Scope) -> some View {
        Button("Rename…", systemImage: "pencil") {}
        Button("Copy Email", systemImage: "doc.on.doc") {}
        Divider()
        Button(scope.isFleetWide ? "Remove from Hub…" : "Remove from This Machine…", systemImage: "trash", role: .destructive) {}
    }

    private static var hubRemoval: DestructiveAction {
        DestructiveAction(
            verb: "Remove", object: "Claude login", identity: "ops@example.com",
            scope: .hub("studio"),
            consequences: ["Sessions using it move to the hub’s other logins."],
            recovery: nil,
            irreversible: "The sign-in is deleted. To use ops@example.com again, someone has to sign in to Claude again.") { nil }
    }

    // MARK: Session

    private var session: some View {
        VStack(alignment: .leading, spacing: Space.p16) {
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
                Text("cargo test -p herder-store migration").font(Theme.mono).foregroundStyle(Theme.secondary)
                    .lineLimit(1).truncationMode(.middle)
                Spacer(minLength: Space.p8)
                Badge("Passed", tone: .success, dot: true)
            }
            .padding(.horizontal, Theme.cellPadding)
            .frame(minHeight: Theme.rowHeight)
            .surface()
            Callout(tone: .warning, title: "Allow git push to origin?",
                    message: "Pushes the branch fix-migration-race from ~/code/app on trash-can-01.") {
                Button("Allow") {}.buttonStyle(.primary)
                Button("Deny") {}.buttonStyle(.secondary)
            }
            Spacer(minLength: Space.p8)
            VStack(alignment: .leading, spacing: Space.p12) {
                Text("Reply to claude…").font(Theme.body).foregroundStyle(Theme.tertiary)
                HStack(spacing: Space.p6) {
                    Badge(text: "claude", symbol: "sparkle")
                    Badge(text: "trash-can-01", symbol: "desktopcomputer")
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
            SectionHeader("Hub studio", count: 3).padding(.horizontal, Space.p4)
            SettingsGroup {
                machine("trash-can-01", "Linux · herder 0.21.0 · 4 sessions", symbol: "server.rack", tone: .success, state: "Connected")
                RowDivider()
                machine("studio-mac", "macOS · herder 0.21.0 · 2 sessions", symbol: "macmini", tone: .success, state: "Connected")
                RowDivider()
                machine("work-mbp", "macOS · last seen 12 min. ago", symbol: "laptopcomputer", tone: .danger, state: "Offline")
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
    @ViewBuilder var actions: Actions
    @ViewBuilder var content: Content

    var body: some View {
        HStack(spacing: 0) {
            if !compact {
                GallerySidebar(selected: selected)
                Rectangle().fill(Theme.stroke).frame(width: 1)
            }
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Space.p8) {
                    Text(title)
                        .font(compact ? Font.largeTitle.weight(.bold) : Theme.page)
                        .foregroundStyle(Theme.text)
                        .lineLimit(1)
                    Spacer(minLength: Space.p8)
                    actions
                }
                .padding(.horizontal, compact ? Space.p16 : Space.p20)
                .frame(minHeight: Theme.headerHeight)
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
        ("Sessions", "text.bubble"), ("Machines", "desktopcomputer"), ("Providers", "person.2"),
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
