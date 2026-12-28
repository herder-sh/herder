import SwiftUI
#if os(macOS)
import KeyboardShortcuts
#endif

/// Every shortcut over the window, by group, with its key as bound now (⌘/, or Help → Keyboard
/// Shortcuts). Read-only: the Mac rebinds them in Settings → Shortcuts. Esc, a click outside or
/// ⌘/ again closes it.
// screen: cheat-sheet
struct CheatSheet: View {
    let close: () -> Void

    var body: some View {
        let keymap = Keymap.shared
        VStack(alignment: .leading, spacing: Space.p20) {
            HStack {
                Text("Keyboard shortcuts").font(Theme.heading).foregroundStyle(Theme.text)
                Spacer()
                #if os(macOS)
                Text("Change them in Settings (⌘,)").font(Theme.meta).foregroundStyle(Theme.tertiary)
                #endif
            }
            // In a short window the columns scroll, under the title.
            ViewThatFits(in: .vertical) {
                columns(keymap)
                ScrollView { columns(keymap) }.scrollIndicators(.automatic)
            }
        }
        .padding(Space.p24)
        .frame(maxWidth: 720)
        .surface(radius: Radius.xl, fill: Theme.sheet)
        .floating()
        .padding(Space.p24)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cheat-sheet")
        .background {
            // Esc closes it, as a sheet.
            Button("Close", action: close).keyboardShortcut(.cancelAction).hidden()
        }
    }

    private func columns(_ keymap: Keymap) -> some View {
        HStack(alignment: .top, spacing: Space.p40) {
            ForEach(Array(keymap.columns.enumerated()), id: \.offset) { _, groups in column(groups) }
        }
    }

    private func column(_ groups: [KeyGroup]) -> some View {
        VStack(alignment: .leading, spacing: Space.p20) {
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: Space.p6) {
                    Text(group.title).font(Theme.title).foregroundStyle(Theme.text)
                    ForEach(group.rows) { row in
                        HStack(spacing: Space.p12) {
                            Text(row.title).font(Theme.body).foregroundStyle(Theme.secondary).lineLimit(1)
                            Spacer(minLength: Space.p8)
                            KeyCaps(label: row.key)
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A shortcut's key in a quiet cap, or a dash when it has none.
struct KeyCaps: View {
    let label: String?

    var body: some View {
        Text(label ?? "—")
            .font(Theme.label)
            .monospacedDigit()
            .foregroundStyle(label == nil ? Theme.tertiary : Theme.text)
            .padding(.horizontal, Space.p6)
            .frame(minWidth: 24, minHeight: 22)
            .background(label == nil ? Color.clear : Theme.raised, in: .rect(cornerRadius: Radius.xs))
    }
}

extension View {
    /// The cheat sheet over the window while `AppCommands` says it shows.
    func cheatSheet() -> some View {
        modifier(CheatSheetOverlay())
    }
}

private struct CheatSheetOverlay: ViewModifier {
    func body(content: Content) -> some View {
        let commands = AppCommands.shared
        content.overlay {
            if commands.showsCheatSheet {
                ZStack {
                    Color.black.opacity(0.35).ignoresSafeArea()
                        .onTapGesture { commands.showsCheatSheet = false }
                    CheatSheet { commands.showsCheatSheet = false }
                }
                .transition(.opacity)
            }
        }
        .animation(.smooth(duration: 0.15), value: commands.showsCheatSheet)
    }
}

#if os(iOS)
/// The You page's row on iPad, whose keyboard has the same keys: opens the cheat sheet.
struct ShortcutsRow: View {
    /// Whether this device shows it: an iPad.
    static var shows: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    var body: some View {
        DataRow(title: "Keyboard shortcuts", open: { AppCommands.shared.showsCheatSheet = true }) {
            KeyCaps(label: Keymap.shared.label(.cheatSheet))
        }
        .accessibilityIdentifier("keyboard-shortcuts")
    }
}
#endif

#if os(macOS)
/// herder’s settings window (⌘,).
public struct HerderSettings: View {
    public init() {}

    public var body: some View {
        TabView {
            Tab("Shortcuts", systemImage: "keyboard") { ShortcutsSettings() }
            Tab("Dictation", systemImage: "mic") { DictationSettings() }
        }
        .frame(width: 520, height: 600)
    }
}

/// Every shortcut by group, each with a recorder and a reset to its default. A key another
/// shortcut has is refused, saying which; KeyboardShortcuts refuses the system's and other
/// menu items' keys.
// screen: shortcut-settings
struct ShortcutsSettings: View {
    var body: some View {
        let keymap = Keymap.shared
        Form {
            ForEach(Shortcut.Group.allCases) { group in
                Section(group.rawValue) {
                    ForEach(group.shortcuts) { shortcut in row(shortcut, keymap: keymap) }
                }
                if group == .general { AgentVoiceSettings() }
            }
            ForEach(KeyGroup.fixed) { group in
                Section {
                    ForEach(group.rows) { row in
                        LabeledContent(row.title) { KeyCaps(label: row.key) }
                    }
                } header: {
                    Text(group.title)
                } footer: {
                    if group == KeyGroup.fixed.last {
                        Text("Typing and list keys stay as they are.").font(.footnote).foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                HStack {
                    Spacer()
                    Button("Restore defaults") {
                        KeyboardShortcuts.reset(Shortcut.allCases.map(\.name))
                    }
                    .disabled(Shortcut.allCases.allSatisfy { isDefault($0, keymap: keymap) })
                }
            }
        }
        .formStyle(.grouped)
        .accessibilityIdentifier("shortcuts-settings")
    }

    private func row(_ shortcut: Shortcut, keymap: Keymap) -> some View {
        LabeledContent {
            HStack(spacing: 6) {
                KeyboardShortcuts.Recorder(for: shortcut.name)
                    .shortcutValidation { key in
                        guard let key = key.toSwiftUI, let other = keymap.conflict(key, for: shortcut) else {
                            return .allow
                        }
                        return .disallow(reason: "\(Shortcut.label(key)) is \(other.title)’s. Change that one first.")
                    }
                Button {
                    KeyboardShortcuts.reset(shortcut.name)
                } label: {
                    Image(systemName: "arrow.counterclockwise")
                }
                .buttonStyle(.borderless)
                .disabled(isDefault(shortcut, keymap: keymap))
                .help("Back to \(Shortcut.label(shortcut.defaultKey))")
                .accessibilityLabel("Reset \(shortcut.title)")
            }
        } label: {
            Text(shortcut.title)
            if let note = shortcut.note { Text(note) }
            if shortcut == .talkToAgent, AgentVoiceMac.shared.keyTaken {
                Text("macOS, another app or another shortcut here has this key. Choose another one.").foregroundStyle(Theme.attention)
            }
        }
    }

    private func isDefault(_ shortcut: Shortcut, keymap: Keymap) -> Bool {
        keymap.keys[shortcut].map { Keymap.same($0, shortcut.defaultKey) } == true
    }
}
#endif
