import Herder
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#else
import GameController
import PhotosUI
#endif

/// The prompt box: the text on top, and inside its bottom edge the settings and permission menus
/// with the send (or stop) button; a footer bar under it says where the session runs.
// screen: composer
struct ComposerBox<Footer: View>: View {
    @Binding var text: String
    /// Images going with the prompt: pasted, dropped or attached.
    @Binding var images: [Herder.Image]
    /// Files of any other type going with the prompt: dropped or attached. The agent gets them
    /// as paths on the session's machine, so they have no marker in the text.
    @Binding var files: [PromptFile]
    let placeholder: String
    /// Edges the box in a colour of its own, as in a child session.
    var tint: Color?
    /// The model menu's groups, from `ModelCatalog.groups`.
    let models: [ModelCatalog.Group]
    /// The provider and model in use; `""` is the provider's default.
    let current: ModelCatalog.Choice
    let mode: PermissionMode?
    let running: Bool
    let choose: (ModelCatalog.Choice) -> Void
    /// The settings the model menu offers after the models: account and machine.
    var settings: [SettingsSection] = []
    /// The skills the prompt can mention with `$`.
    var skills: [SessionSkill] = []
    let setMode: (PermissionMode) -> Void
    let send: () -> Void
    let stop: () -> Void
    /// The draft it writes, by `Draft.key`: Speak to Chat has it start dictating as it shows.
    var draftKey: String?
    @ViewBuilder var footer: Footer
    @State private var editing = false
    /// Long pastes, shown as chips and sent in place of their markers.
    @State private var pastes: [String] = []
    @State private var imageError: String?
    @State private var dictation = Dictation()
    /// The text before dictation started; what is heard follows it.
    @State private var dictatedAfter = ""
    /// Who this composer is to `AppCommands`, which stops its dictation.
    @State private var composerId = UUID()
    #if os(iOS)
    /// Photos picked to attach, until they load.
    @State private var picked: [PhotosPickerItem] = []
    @State private var pickingPhotos = false
    @State private var takingPhoto = false
    @State private var importing = false
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    @Environment(\.focusesPrompt) private var focusesPrompt

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                if !skillMatches.isEmpty {
                    SkillPicker(skills: Array(skillMatches.prefix(6)), choose: mention)
                    Rectangle().fill(Theme.stroke).frame(height: 1)
                } else if SkillMention.query(in: text) == "" && skills.isEmpty {
                    // A bare `$` with nothing to pick says why, rather than nothing at all.
                    Label("No skills yet. Add them under Skills.", systemImage: "book.closed")
                        .font(Theme.meta).foregroundStyle(Theme.tertiary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, Space.p16).padding(.vertical, Space.p12)
                        .accessibilityIdentifier("skill-picker-empty")
                    Rectangle().fill(Theme.stroke).frame(height: 1)
                }
                if !files.isEmpty { FileStrip(files: files) { files.remove(at: $0) } }
                #if os(macOS)
                PromptEditor(
                    text: $text, focused: $editing, images: images, pastes: pastes, skills: skills,
                    addImages: add, addFiles: attach, addPaste: addPaste, submit: submit,
                    complete: completeMention)
                    .overlay(alignment: .topLeading) {
                        if text.isEmpty { Text(placeholder).foregroundStyle(Theme.tertiary).allowsHitTesting(false) }
                    }
                    .padding(.horizontal, Space.p16)
                    .padding(.top, Space.p12)
                    .padding(.bottom, Space.p4)
                #else
                if !images.isEmpty { AttachmentStrip(images: images, remove: remove) }
                let mentioned = SkillMention.mentioned(in: text, skills: skills)
                if !mentioned.isEmpty {
                    SkillStrip(skills: mentioned) { text = SkillMention.remove($0.name, from: text) }
                }
                PromptEditor(
                    text: $text, focused: $editing, addImages: add, addPaste: addPaste, submit: submit,
                    complete: completeMention)
                    .overlay(alignment: .topLeading) {
                        if text.isEmpty { Text(placeholder).foregroundStyle(Theme.tertiary).allowsHitTesting(false) }
                    }
                    .padding(.horizontal, compact ? Space.p12 : Space.p16)
                    .padding(.top, Space.p12)
                    .padding(.bottom, Space.p4)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                #endif
                // The permission menu drops its label before the row runs wider than the box.
                ViewThatFits(in: .horizontal) {
                    toolbar(labels: true)
                    toolbar(labels: false)
                }
                .padding(.horizontal, Space.p8)
                .padding(.bottom, Space.p8)
            }
            .surface(radius: Radius.xl, border: edge)
            .contentShape(.rect)
            .onTapGesture { focus() }
            .onDrop(of: [.fileURL, .image], isTargeted: nil) { providers in
                Task {
                    // A file on this device goes by its URL, as picked; an image dragged out of
                    // an app, by its bytes.
                    let urls = await FileAttachment.urls(providers)
                    if urls.isEmpty {
                        text += add(await ImageAttachment.load(providers))
                    } else {
                        attach(urls)
                    }
                }
                return true
            }
            // Where it runs, as plain text under the box, lined up with the prompt's text.
            HStack(spacing: compact ? Space.p12 : Space.p16) { footer }
                .font(Theme.meta)
                .foregroundStyle(Theme.tertiary)
                // One line on a phone too: what does not fit truncates rather than wrapping.
                .lineLimit(compact ? 1 : nil)
                .padding(.horizontal, compact ? Space.p12 : Space.p16)
                .padding(.top, Space.p8)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        #if os(iOS)
        // On the box, not the toolbar: `ViewThatFits` holds two of those.
        .photosPicker(isPresented: $pickingPhotos, selection: $picked, matching: .images,
                      preferredItemEncoding: .compatible)
        .onChange(of: picked) {
            guard !picked.isEmpty else { return }
            let items = picked
            picked = []
            Task { await attach(items) }
        }
        .fullScreenCover(isPresented: $takingPhoto) {
            CameraPicker { data in
                takingPhoto = false
                if let data { attach(photo: data) }
            }
            .ignoresSafeArea()
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls): attach(urls)
            case .failure(let error): imageError = error.localizedDescription
            }
        }
        #endif
        .onAppear { if focusesOnAppear { focus() } }
        // Dictate in the menu bar.
        .focusedSceneValue(\.dictationCommand, DictationCommand(listening: dictation.listening, toggle: toggleDictation))
        // Speak to Chat: it listens once this draft shows, after the draft's kept text is in.
        .onChange(observing: { AppCommands.shared.listening }, initial: true) { _, _ in
            guard AppCommands.shared.takeListening(for: draftKey) else { return }
            Task { if !dictation.listening { toggleDictation() } }
        }
        // So Speak to Chat's key stops what it started.
        .onChange(of: dictation.listening) { _, listening in
            AppCommands.shared.dictation(composerId, stop: listening ? { [dictation] in dictation.stop() } : nil)
        }
        // So Speak to Chat dictates here while this shows, rather than opening a chat.
        .onAppear { AppCommands.shared.composer(composerId, toggle: toggleDictation) }
        .onDisappear {
            AppCommands.shared.dictation(composerId, stop: nil)
            AppCommands.shared.composer(composerId, toggle: nil)
        }
        .onChange(of: text) {
            // A chip deleted from the text takes its image or paste with it.
            PromptText.prune(.image, items: &images, text: &text)
            PromptText.prune(.paste, items: &pastes, text: &text)
        }
    }

    /// Attach, the model and permission menus, dictation and send, inside the box's bottom edge.
    /// Attach leads the row and the mic sits by Send, on its far side, so a thumb reaching for
    /// one does not land on the other.
    private func toolbar(labels: Bool) -> some View {
        HStack(spacing: 4) {
            attachControl.composerControl("attach")
            ModelPicker(groups: models, current: current, sections: settings, choose: choose)
                .composerControl("model")
            Menu {
                ForEach([PermissionMode.readOnly, .ask, .autoEdit, .fullAccess], id: \.self) { option in
                    Button { setMode(option) } label: {
                        if option == mode { Label(option.label, systemImage: "checkmark") } else { Text(option.label) }
                    }
                }
            } label: {
                MenuLabel(symbol: mode == .fullAccess ? "lock.open" : "lock", text: mode?.label ?? "Permissions", showsText: labels)
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
            Spacer(minLength: Space.p8)
            if let problem = imageError ?? dictation.error {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .font(Theme.meta).foregroundStyle(Theme.failure).lineLimit(2)
            } else if dictation.downloading {
                Label { Text("Downloading the speech model…") } icon: { ProgressView().controlSize(.mini) }
                    .font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
            }
            DictationButton(listening: dictation.listening, action: toggleDictation).composerControl("dictate")
            if running && nothingToSend {
                CircleButton(symbol: "stop.fill", help: "Interrupt", action: stop).composerControl("stop")
            } else {
                CircleButton(symbol: "arrow.up", help: "Send", shortcut: .send, action: submit)
                    .disabled(nothingToSend)
                    .keyboardShortcut(.send)
                    .composerControl("send")
            }
        }
    }

    /// Attach: on the Mac it picks files; on iOS it offers the camera, the photo library and
    /// files.
    @ViewBuilder private var attachControl: some View {
        #if os(macOS)
        Button(action: attach) { attachLabel }
            .buttonStyle(IconButtonStyle())
            .help("Attach files and images (or paste or drop them)")
            .accessibilityLabel("Attach")
            .accessibilityIdentifier("attach")
        #else
        Menu {
            if CameraPicker.available {
                Button { takingPhoto = true } label: { Label("Take Photo", systemImage: "camera") }
                    .accessibilityIdentifier("attach-camera")
            }
            // A `PhotosPicker` in a menu goes with the menu as it closes, before it presents.
            Button { pickingPhotos = true } label: { Label("Photo Library", systemImage: "photo.on.rectangle") }
                .accessibilityIdentifier("attach-images")
            Button { importing = true } label: { Label("Choose Files", systemImage: "folder") }
                .accessibilityIdentifier("attach-files")
        } label: {
            attachLabel
        }
        .menuStyle(.button).buttonStyle(IconButtonStyle()).menuIndicator(.hidden)
        .accessibilityLabel("Attach")
        .accessibilityIdentifier("attach")
        #endif
    }

    private var isFocused: Bool { editing }

    private var attachLabel: some View {
        SwiftUI.Image(systemName: "plus")
    }

    /// The box's border: the child session's colour when it has one, stronger while typing.
    private var edge: Color {
        if let tint { return tint.opacity(isFocused ? 0.7 : 0.4) }
        return isFocused ? Theme.strokeStrong : Theme.stroke
    }

    /// A phone's width: the box and its footer sit closer to the edges.
    private var compact: Bool {
        #if os(macOS)
        false
        #else
        sizeClass == .compact
        #endif
    }

    /// The prompt takes focus as it appears on the Mac and on an iPad with a hardware keyboard,
    /// unless the session opened in place of one archived from its list, whose keyboard it keeps.
    /// On iPhone the session opens on its transcript: the keyboard waits for a tap on the prompt.
    private var focusesOnAppear: Bool {
        guard focusesPrompt else { return false }
        #if os(macOS)
        return true
        #else
        return UIDevice.current.userInterfaceIdiom == .pad && GCKeyboard.coalesced != nil
        #endif
    }

    private func focus() { editing = true }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var nothingToSend: Bool { trimmed.isEmpty && images.isEmpty && files.isEmpty }

    /// The skills the `$` mention being typed picks.
    private var skillMatches: [SessionSkill] {
        SkillMention.query(in: text).map { SkillMention.matches($0, in: skills) } ?? []
    }

    private func mention(_ skill: SessionSkill) {
        text = SkillMention.complete(text, with: skill.name)
        focus()
    }

    /// Chooses the skill picker's first skill, as Tab does; `false` when the picker is closed.
    private func completeMention() -> Bool {
        guard let first = skillMatches.first else { return false }
        mention(first)
        return true
    }

    /// Sends the prompt; while the skill picker is open, Return chooses its first skill instead.
    private func submit() {
        if completeMention() { return }
        dictation.cancel()
        text = PromptText.expand(text, pastes: pastes)
        pastes = []
        send()
    }

    private func toggleDictation() {
        if dictation.listening {
            dictation.stop()
            return
        }
        dictatedAfter = text.isEmpty || text.hasSuffix(" ") || text.hasSuffix("\n") ? text : text + " "
        focus()
        Task { await dictation.start { heard in text = dictatedAfter + heard } }
    }

    private func remove(_ index: Int) {
        PromptText.remove(.image, at: index, items: &images, text: &text)
    }

    /// The bytes of the images and files the prompt carries.
    private var carried: Int {
        images.reduce(0) { $0 + $1.data.count } + files.reduce(0) { $0 + $1.data.count }
    }

    /// Adds the images that fit in the prompt, and says so when one does not; returns a
    /// `[Image #N]` marker for each, numbered in the order they go to the agent, so the prompt
    /// can refer to them.
    private func add(_ added: [Herder.Image]) -> String {
        let fitting = ImageAttachment.fitting(added, carried: carried)
        if let refused = fitting.refused { imageError = refused }
        return fitting.images.map { image in
            images.append(image)
            return PromptText.marker(.image, images.count)
        }
        .map { marker in text.isEmpty || text.hasSuffix(" ") || text.hasSuffix("\n") ? marker + " " : " " + marker + " " }
        .joined()
    }

    /// Attaches files picked, imported or dropped: pictures as images, with their markers at
    /// the end of the text, anything else as files. Says why one could not go.
    private func attach(_ urls: [URL]) {
        // Files imported on iOS are outside the app's sandbox until it asks.
        let scoped = urls.filter { $0.startAccessingSecurityScopedResource() }
        defer { scoped.forEach { $0.stopAccessingSecurityScopedResource() } }
        let sorted = FileAttachment.sort(urls)
        imageError = sorted.refused
        text += add(sorted.images)
        let fitting = FileAttachment.fitting(sorted.files, carried: carried)
        files += fitting.files
        if let refused = fitting.refused { imageError = refused }
    }

    /// Keeps a long paste; returns its `[Pasted text #N]` marker.
    private func addPaste(_ pasted: String) -> String {
        pastes.append(pasted)
        return PromptText.marker(.paste, pastes.count) + " "
    }

    #if os(macOS)
    /// Picks files of any type to attach, several at once.
    private func attach() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return }
        attach(panel.urls)
    }
    #else
    /// Attaches photos picked from the library, in the order they were picked.
    private func attach(_ items: [PhotosPickerItem]) async {
        var added: [Herder.Image] = []
        imageError = nil
        for item in items {
            do {
                guard let data = try await item.loadTransferable(type: Data.self) else { continue }
                added.append(try ImageAttachment.make(data))
            } catch {
                imageError = error.localizedDescription
            }
        }
        text += add(added)
    }

    /// Attaches a photo the camera took, its marker at the end of the text.
    private func attach(photo data: Data) {
        do {
            imageError = nil
            text += add([try ImageAttachment.make(data)])
        } catch {
            imageError = error.localizedDescription
        }
    }
    #endif
}

/// A menu's label in the composer: icon, text and a chevron.
struct MenuLabel: View {
    let symbol: String
    let text: String
    /// Off where the row has no room for the text; it stays the accessibility label.
    var showsText = true

    @State private var hovering = false

    var body: some View {
        HStack(spacing: Space.p6) {
            Image(systemName: symbol).imageScale(.small)
            if showsText { Text(text).lineLimit(1) }
            Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Theme.tertiary)
        }
        .composerMenuLabel(active: hovering)
        .onHover { hovering = $0 }
        .accessibilityLabel(text)
    }
}

extension View {
    /// The look of a menu's label in the composer's bottom row (`MenuLabel`, `ModelPicker`):
    /// quiet text that lights while hovered or open.
    func composerMenuLabel(active: Bool) -> some View {
        font(Theme.label)
            .foregroundStyle(active ? Theme.text : Theme.secondary)
            .padding(.horizontal, Space.p8)
            .frame(height: ControlHeight.md)
            .background(active ? Theme.raised : .clear, in: .rect(cornerRadius: Radius.sm))
            .contentShape(.rect)
            .animation(Motion.quick, value: active)
            .hitTarget()
    }
}

/// The composer's microphone: dictates on this device, pulsing while it listens.
// screen: dictation
struct DictationButton: View {
    let listening: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            // `IconButton`'s look, with listening held in the accent's quiet fill.
            SwiftUI.Image(systemName: listening ? "mic.fill" : "mic")
                .font(.callout.weight(.medium))
                .foregroundStyle(listening ? Theme.accent : hovering ? Theme.text : Theme.secondary)
                .symbolEffect(.pulse, isActive: listening)
                .frame(width: ControlHeight.md, height: ControlHeight.md)
                .background(listening ? Theme.accentSubtle : hovering ? Theme.raised : .clear,
                            in: .rect(cornerRadius: Radius.md))
                .animation(Motion.quick, value: hovering)
                .hitTarget()
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        // Its key is the menu bar's Dictate (`HerderCommands`).
        .help(listening ? "Stop dictating" : "Dictate, on this device", shortcut: .dictate)
        .accessibilityLabel(listening ? "Stop dictating" : "Dictate")
    }
}

/// A footer item: an icon and text, as a menu when it can change.
struct FooterItem<Items: View>: View {
    let symbol: String
    let text: String
    @ViewBuilder var items: Items

    var body: some View {
        Menu {
            items
        } label: {
            HStack(spacing: Space.p4) {
                Image(systemName: symbol)
                Text(text).lineLimit(1)
                Image(systemName: "chevron.down").font(.caption2)
            }
            .contentShape(.rect)
            .hitTarget()
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
        // Truncates rather than widening the footer past a phone's width.
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// A round send/stop button in the primary style; a quiet grey while it is disabled.
struct CircleButton: View {
    let symbol: String
    let help: String
    /// The shortcut its tooltip names.
    var shortcut: Shortcut?
    let action: () -> Void
    @Environment(\.isEnabled) private var enabled

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.callout.weight(.bold))
                .foregroundStyle(enabled ? Theme.onAccent : Theme.tertiary)
                .frame(width: ControlHeight.md, height: ControlHeight.md)
                .primaryFill(in: .circle, on: enabled)
                .animation(Motion.quick, value: enabled)
                .hitTarget()
        }
        .buttonStyle(.plain)
        .tooltip(shortcut.map { Keymap.shared.help(help, $0) } ?? help)
        .accessibilityLabel(help)
    }
}

extension Fleet {
    /// The providers a machine has accounts for.
    func providers(on hostId: HostId) -> [Provider] {
        Array(Set(machines.first { $0.hostId == hostId }?.accounts.map(\.provider) ?? []))
    }

    /// The model menu's groups on a machine: the providers' models with the ones used there.
    func modelGroups(
        on hostId: HostId, providers: [Provider], current: ModelCatalog.Choice, offersDefault: Bool
    ) -> [ModelCatalog.Group] {
        ModelCatalog.groups(
            providers: providers, current: current,
            used: Dictionary(uniqueKeysWithValues: Set(providers).map { ($0, lists.usedModels[hostId]?[$0] ?? []) }),
            offersDefault: offersDefault)
    }

    /// What a new session on a machine starts on: the default provider there, on its default
    /// model.
    func draftChoice(on hostId: HostId, projectId: String?) -> ModelCatalog.Choice {
        let provider = defaultProvider(on: hostId, projectId: projectId) ?? ""
        return ModelCatalog.Choice(provider: provider, model: ModelCatalog.defaultModel(provider))
    }

    /// A draft's choice once it moves to another machine: kept while that machine has an
    /// account for its provider, else that machine's default.
    func draftChoice(_ choice: ModelCatalog.Choice, movedTo hostId: HostId, projectId: String?) -> ModelCatalog.Choice {
        providers(on: hostId).contains(choice.provider) ? choice : draftChoice(on: hostId, projectId: projectId)
    }
}

/// Where the composer's bottom-row controls lay out, by name, in global coordinates: what
/// `ComposerLayoutTests` checks the row's order against.
struct ComposerControlFrames: PreferenceKey {
    static let defaultValue: [String: CGRect] = [:]

    static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue()) { $1 }
    }
}

extension View {
    fileprivate func composerControl(_ name: String) -> some View {
        background(GeometryReader { proxy in
            Color.clear.preference(key: ComposerControlFrames.self, value: [name: proxy.frame(in: .global)])
        })
    }
}

extension EnvironmentValues {
    /// Whether a session's prompt takes the keyboard as it appears (`ComposerBox`).
    @Entry var focusesPrompt = true
}
