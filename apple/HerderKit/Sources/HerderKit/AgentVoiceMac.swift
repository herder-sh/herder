#if os(macOS)
import AppKit
import Herder
import KeyboardShortcuts
import Observation
import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers

/// Talking to the person's agent from any app on the Mac: its system-wide key, the capsule under
/// the menu bar, and the agent's mark in it. One for the app, from launch, with or without a
/// window.
@MainActor
@Observable
final class AgentVoiceMac: NSObject, NSMenuDelegate {
    static let shared = AgentVoiceMac()
    private static let markKey = "showsAgentInMenuBar"
    private static let askedKey = "askedToOpenAtLogin"
    /// Escape, taken from the app in front only while herder listens.
    private static let escape = KeyboardShortcuts.Name("stopTalkingToAgent", initial: .init(.escape, modifiers: []))

    /// Escape with the talk key's modifiers, which the person still holds while they talk.
    private static let heldEscape = KeyboardShortcuts.Name("stopTalkingToAgentHeld")

    /// ⌘V, taken from the app in front only while herder listens and an image is on the clipboard.
    private static let paste = KeyboardShortcuts.Name("addImageToAgent", initial: .init(.v, modifiers: .command))
    /// V with the talk key's modifiers.
    private static let heldPaste = KeyboardShortcuts.Name("addImageToAgentHeld")

    /// Whether ⌘V adds the clipboard's image now.
    private(set) var pastes = false
    /// Whether macOS refused the key or uses it itself, or another shortcut of herder's has it:
    /// the line then shows none.
    private(set) var keyTaken = false
    /// Whether the agent's mark is in the menu bar, while there is an agent.
    var showsMark = UserDefaults.standard.object(forKey: AgentVoiceMac.markKey) as? Bool ?? true {
        didSet { UserDefaults.standard.set(showsMark, forKey: Self.markKey) }
    }

    @ObservationIgnored private let voice = AgentVoice.shared
    @ObservationIgnored private var fleet: Fleet?
    @ObservationIgnored private var panel: NSPanel?
    @ObservationIgnored private var item: NSStatusItem?
    /// Open to pick images.
    @ObservationIgnored private var picker: NSOpenPanel?
    @ObservationIgnored private var clipboard: Task<Void, Never>?
    @ObservationIgnored private var removed: NSKeyValueObservation?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []

    /// The key as it reads now, or `nil` for none that works.
    var key: String? { keyTaken ? nil : Keymap.shared.label(.talkToAgent) }

    /// Follows the key, and shows the capsule and the mark for `fleet`'s agent, from now on.
    func start(_ fleet: Fleet) {
        guard self.fleet == nil else { return }
        self.fleet = fleet
        voice.fleet = fleet
        voice.asksLogin = { [weak self] in self?.asksLogin() ?? false }
        voice.changed = { [weak self] state in self?.show(state) }
        KeyboardShortcuts.disable(Self.escape, Self.heldEscape, Self.paste, Self.heldPaste)
        for name in [Self.paste, Self.heldPaste] {
            KeyboardShortcuts.onKeyDown(for: name) { [weak self] in self?.pasteImages() }
        }
        KeyboardShortcuts.onKeyDown(for: Self.escape) { [voice] in voice.cancel() }
        KeyboardShortcuts.onKeyDown(for: Self.heldEscape) { [voice] in voice.cancel() }
        KeyboardShortcuts.onKeyDown(for: Shortcut.talkToAgent.name) { [voice] in voice.press() }
        KeyboardShortcuts.onKeyUp(for: Shortcut.talkToAgent.name) { [voice] in voice.release() }
        checkKey()
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: Notification.Name("KeyboardShortcuts_shortcutByNameDidChange"),
                               object: nil, queue: .main) { [weak self] _ in
                // Once the new key is registered.
                Task { @MainActor [weak self] in self?.checkKey() }
            },
            center.addObserver(forName: NSApplication.willTerminateNotification, object: nil, queue: .main) { [voice] _ in
                MainActor.assumeIsolated { voice.keepAll() }
            },
            // The menu bar takes nothing before the app has launched, and this runs earlier.
            center.addObserver(forName: NSApplication.didFinishLaunchingNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.followMark() }
            },
        ]
    }

    private func checkKey() {
        let name = Shortcut.talkToAgent.name
        let key = name.shortcut
        let shared = key?.toSwiftUI.map { Keymap.shared.conflict($0, for: .talkToAgent) != nil } ?? false
        keyTaken = key.map { shared || $0.isTakenBySystem || !KeyboardShortcuts.isEnabled(for: name) } ?? false
        for (name, pressed) in [(Self.heldEscape, KeyboardShortcuts.Shortcut(.escape, modifiers: [])),
                                (Self.heldPaste, KeyboardShortcuts.Shortcut(.v, modifiers: .command))] {
            let held = Self.pressing(pressed, with: key)
            // Setting it calls this again.
            if name.shortcut != held { KeyboardShortcuts.setShortcut(held, for: name) }
        }
    }

    /// `pressed` as it comes while `key` is held; `nil` when that is `pressed` itself, or `key`.
    static func pressing(_ pressed: KeyboardShortcuts.Shortcut, with key: KeyboardShortcuts.Shortcut?) -> KeyboardShortcuts.Shortcut? {
        guard let key, key.carbonModifiers != 0, key.carbonKeyCode != pressed.carbonKeyCode else { return nil }
        let held = KeyboardShortcuts.Shortcut(carbonKeyCode: pressed.carbonKeyCode, carbonModifiers: key.carbonModifiers)
        return held == pressed ? nil : held
    }

    private func asksLogin() -> Bool {
        guard !UserDefaults.standard.bool(forKey: Self.askedKey), !OpensAtLogin.shared.on else { return false }
        UserDefaults.standard.set(true, forKey: Self.askedKey)
        return true
    }

    // MARK: The capsule

    private func show(_ state: AgentVoice.State) {
        takeKeys()
        clipboard?.cancel()
        if state == .listening {
            // An image can be copied meanwhile, as a screenshot is. The clipboard tells nobody.
            clipboard = Task { [weak self] in
                var seen = NSPasteboard.general.changeCount
                while (try? await Task.sleep(for: .milliseconds(300))) != nil {
                    let now = NSPasteboard.general.changeCount
                    if now != seen { self?.takeKeys() }
                    seen = now
                }
            }
        } else {
            picker?.cancel(nil)
        }
        guard state != .idle else {
            voice.hovered = false
            panel?.orderOut(nil)
            return
        }
        let panel = panel ?? makePanel()
        self.panel = panel
        // Where the person works: the screen of the window that has the keyboard. Moved only as
        // it comes, not under the pointer.
        if !panel.isVisible, let screen = NSScreen.main {
            let area = screen.visibleFrame
            panel.setFrameTopLeftPoint(NSPoint(x: area.midX - panel.frame.width / 2, y: area.maxY - 4))
        }
        panel.orderFrontRegardless()
    }

    /// Takes Escape and ⌘V from the app in front, or gives them back.
    private func takeKeys() {
        let (listens, pastes) = Self.takes(voice.state, picking: picker != nil, image: ImageAttachment.available())
        func take(_ names: KeyboardShortcuts.Name..., when takes: Bool) {
            if takes { KeyboardShortcuts.enable(names) } else { KeyboardShortcuts.disable(names) }
        }
        take(Self.escape, Self.heldEscape, when: listens)
        take(Self.paste, Self.heldPaste, when: pastes)
        if self.pastes != pastes { self.pastes = pastes }
    }

    /// Whether Escape and ⌘V are herder's: only while it listens, and ⌘V only with an `image` to
    /// paste. While the person is `picking` one, their keys are the picker's.
    static func takes(_ state: AgentVoice.State, picking: Bool, image: Bool) -> (escape: Bool, paste: Bool) {
        let listens = state == .listening && !picking
        return (listens, listens && image)
    }

    /// The key that adds the clipboard's image: with the talk key held, V alone is left to press.
    fileprivate var pasteKey: String? {
        guard pastes else { return nil }
        return voice.tapped || Self.heldPaste.shortcut == nil ? "⌘V" : "V"
    }

    private func pasteImages() {
        let images = ImageAttachment.from()
        voice.add(images, refused: images.isEmpty ? "That image cannot be sent." : nil)
    }

    /// Picks images while herder listens on, then gives the keyboard back to the app that had it.
    private func pickImages() {
        guard picker == nil, voice.state == .listening else { return }
        voice.goOn()
        let picker = NSOpenPanel()
        picker.allowedContentTypes = [.image]
        picker.allowsMultipleSelection = true
        picker.canChooseDirectories = false
        self.picker = picker
        takeKeys()
        let before = NSWorkspace.shared.frontmostApplication
        NSApp.activate()
        picker.begin { [weak self] response in
            guard let self else { return }
            self.picker = nil
            if response == .OK { voice.add(picker.urls) }
            takeKeys()
            // Unless they are in another app by now.
            if NSApp.isActive, let before, before != .current {
                NSApp.yieldActivation(to: before)
                before.activate()
            }
        }
    }

    private func makePanel() -> NSPanel {
        // Tall enough for a question, four lines of words, images and the buttons.
        let size = CGSize(width: AgentCapsule.width + 60, height: 420)
        let panel = CapsulePanel(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless, .nonactivatingPanel],
                                 backing: .buffered, defer: false)
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.hidesOnDeactivate = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        // The capsule draws its own; round the window's edge it would follow its clear parts.
        panel.hasShadow = false
        panel.isReleasedWhenClosed = false
        panel.appearance = NSAppearance(named: .darkAqua)
        panel.contentView = CapsuleHost(rootView: AnyView(
            CapsuleContent(mac: self, voice: voice)
                .frame(width: size.width, height: size.height, alignment: .top)
                // Dark only for now, as herder's window.
                .environment(\.colorScheme, .dark)))
        return panel
    }

    fileprivate func act(_ act: AgentCapsule.Act) {
        switch act {
        case .reply: return voice.toggle()
        case .attach: return pickImages()
        default: voice.dismiss()
        }
        switch act {
        case .openChat: AppCommands.shared.bringForward(.openAgentChat)
        case .openHerder: AppCommands.shared.bringForward()
        case .openSettings:
            if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone") {
                NSWorkspace.shared.open(url)
            }
        case .login(let opens): if opens { OpensAtLogin.shared.set(true) }
        case .reply, .attach: break
        }
    }

    fileprivate var agentName: String { fleet?.agentName ?? "Your agent" }

    // MARK: The menu bar

    /// Keeps the mark as the agent is: there while there is an agent, amber when it needs the
    /// person. Looked at again a moment after what it says changed, as its session streams.
    private func followMark() {
        guard let fleet else { return }
        let mark = withObservationTracking {
            (shows: showsMark && AgentLine.shows(fleet), name: fleet.agentName, attention: AgentLine.now(fleet)?.badge != nil)
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                try? await Task.sleep(for: .milliseconds(300))
                self?.followMark()
            }
        }
        guard mark.shows else {
            removed = nil
            if let shown = self.item { NSStatusBar.system.removeStatusItem(shown) }
            self.item = nil
            return
        }
        let item = self.item ?? makeItem()
        self.item = item
        item.button?.image = Self.image(mark.name, attention: mark.attention)
        item.button?.toolTip = mark.name
    }

    private func makeItem() -> NSStatusItem {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        // ⌘-dragged out of the menu bar, it stays out until Settings puts it back.
        item.behavior = .removalAllowed
        item.isVisible = true
        let menu = NSMenu()
        menu.delegate = self
        item.menu = menu
        removed = item.observe(\.isVisible, options: [.new]) { [weak self] _, change in
            guard change.newValue == false else { return }
            Task { @MainActor [weak self] in self?.showsMark = false }
        }
        return item
    }

    static func image(_ name: String, attention: Bool) -> NSImage? {
        let letter = AgentMark.initial(name).lowercased()
        let image = NSImage(systemSymbolName: "\(letter).circle.fill", accessibilityDescription: name)
            ?? NSImage(systemSymbolName: "person.crop.circle.fill", accessibilityDescription: name)
        guard attention else {
            image?.isTemplate = true
            return image
        }
        let amber = image?.withSymbolConfiguration(NSImage.SymbolConfiguration(paletteColors: [.black, NSColor(Theme.attention)]))
        amber?.isTemplate = false
        return amber
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let fleet else { return }
        if let line = AgentLine.now(fleet) {
            let state = NSMenuItem(title: line.text, action: nil, keyEquivalent: "")
            state.isEnabled = false
            menu.addItem(state)
            menu.addItem(.separator())
        }
        for (title, action) in [("Talk to \(fleet.agentName)", #selector(talk)), ("Open chat", #selector(openChat)),
                                ("Open herder", #selector(openHerder))] {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            menu.addItem(item)
        }
    }

    @objc private func talk() { voice.toggle() }
    @objc private func openChat() { act(.openChat) }
    @objc private func openHerder() { act(.openHerder) }
}

/// Never takes the keyboard from the app in front.
final class CapsulePanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    override func sendEvent(_ event: NSEvent) { super.sendEvent(Self.plain(event)) }

    /// A click with ⌃ down is a click here, not a menu's: the person may hold the talk key.
    static func plain(_ event: NSEvent) -> NSEvent {
        guard event.type == .leftMouseDown || event.type == .leftMouseUp, event.modifierFlags.contains(.control) else { return event }
        return NSEvent.mouseEvent(with: event.type, location: event.locationInWindow,
                                  modifierFlags: event.modifierFlags.subtracting(.control), timestamp: event.timestamp,
                                  windowNumber: event.windowNumber, context: nil, eventNumber: event.eventNumber,
                                  clickCount: event.clickCount, pressure: event.pressure) ?? event
    }
}

/// Its buttons work on the first click, in a window that never is the active one.
private final class CapsuleHost: NSHostingView<AnyView> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

/// The capsule in its window, read anew as what it shows changes.
private struct CapsuleContent: View {
    let mac: AgentVoiceMac
    let voice: AgentVoice

    var body: some View {
        if voice.state != .idle {
            AgentCapsule(voice: voice, name: mac.agentName, key: mac.key, pasteKey: mac.pasteKey, act: mac.act)
        }
    }
}

/// Whether herder opens as the person logs in.
@MainActor
@Observable
final class OpensAtLogin {
    static let shared = OpensAtLogin()
    private(set) var on = SMAppService.mainApp.status == .enabled
    /// macOS waits for the person to allow it in System Settings.
    private(set) var needsApproval = SMAppService.mainApp.status == .requiresApproval
    private(set) var error: String?

    func set(_ opens: Bool) {
        do {
            if opens { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            error = nil
        } catch {
            self.error = describe(error)
        }
        refresh()
    }

    func refresh() {
        on = SMAppService.mainApp.status == .enabled
        needsApproval = SMAppService.mainApp.status == .requiresApproval
    }
}

/// The microphone at the end of the agent's line, with the key that does the same.
struct AgentTalkButton: View {
    let fleet: Fleet

    var body: some View {
        let voice = AgentVoice.shared
        // Not on the demo's line: what is said goes to the person's own agent.
        if voice.fleet === fleet {
            let key = AgentVoiceMac.shared.key
            HStack(spacing: Space.p6) {
                if let key {
                    Text("Hold \(key)").font(Theme.meta).foregroundStyle(Theme.tertiary).fixedSize()
                }
                IconButton(symbol: voice.state == .listening ? "mic.fill" : "mic", help: "Talk to your agent",
                           shortcut: .talkToAgent) { voice.toggle() }
                    .accessibilityIdentifier("agent-talk")
            }
        }
    }
}

/// Settings' switches for talking to the agent.
struct AgentVoiceSettings: View {
    var body: some View {
        @Bindable var mac = AgentVoiceMac.shared
        let login = OpensAtLogin.shared
        Section("Your agent") {
            Toggle("Show in the menu bar", isOn: $mac.showsMark)
            Toggle(isOn: Binding(get: { login.on || login.needsApproval }, set: { login.set($0) })) {
                Text("Open herder at login")
                Text("The key that talks to your agent works only while herder runs.")
            }
            if login.needsApproval {
                Button("Allow it in System Settings") { SMAppService.openSystemSettingsLoginItems() }
            }
            if let error = login.error { Text(error).font(.footnote).foregroundStyle(Theme.attention) }
        }
        .onAppear { login.refresh() }
    }
}
#endif
