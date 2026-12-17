import SwiftUI

// screen: dictation-settings
struct DictationSettings: View {
    /// Who sizes and removes Apple's shared speech models: the system the app runs on.
    #if os(macOS)
    static let sharedModelsNote = "macOS manages the size and removal of shared Apple speech models."
    #else
    static let sharedModelsNote = "iOS manages the size and removal of shared Apple speech models."
    #endif
    @AppStorage(Dictation.Engine.preferenceKey) private var engine: Dictation.Engine = Dictation.Engine.defaultEngine
    @AppStorage(ComposerWhisper.Model.preferenceKey) private var whisperModel: ComposerWhisper.Model = .turbo
    @AppStorage(Dictation.Engine.languagePreferenceKey) private var languages = Dictation.Engine.defaultLanguages
    @State private var search = ""
    @State private var appleLanguages: Set<String> = []
    @State private var appleInstalled: Set<String> = []
    @State private var appleReserved: Set<String> = []
    @State private var whisperInstalled = false
    @State private var whisperBytes: Int64 = 0
    @State private var busy = false
    @State private var downloadProgress: Double?
    @State private var confirmingRemoval = false
    @State private var modelToRemove: ComposerWhisper.Model?
    @State private var error: String?

    private var selected: Set<String> { Set(languages.split(separator: ",").map(String.init)) }

    var body: some View {
        Form {
            Section("Speech recognition") {
                Picker("Engine", selection: $engine) {
                    ForEach(Dictation.Engine.allCases, id: \.self) { engine in
                        Text(engine.title).tag(engine)
                    }
                }
                .disabled(busy)
                if engine == .whisper {
                    Picker("Model", selection: $whisperModel) {
                        ForEach(ComposerWhisper.Model.allCases, id: \.self) { model in
                            Text(model.title).tag(model)
                        }
                    }
                    .disabled(busy)
                    Text(whisperModel.summary).font(.footnote).foregroundStyle(.secondary)
                } else {
                    Text("Uses speech models provided and managed by Apple.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            Section("Model storage") {
                if engine == .whisper {
                    LabeledContent("On disk", value: ByteCountFormatter.string(fromByteCount: whisperBytes, countStyle: .file))
                    LabeledContent("Download size", value: ByteCountFormatter.string(
                        fromByteCount: whisperModel.downloadBytes, countStyle: .file
                    ))
                    Button(whisperInstalled ? "Downloaded" : "Download model") {
                        let choice = whisperModel
                        run {
                            try await ComposerWhisper.prepare(choice, downloadIfMissing: true) { progress in
                                let fraction = progress.fractionCompleted
                                Task { @MainActor in if busy { downloadProgress = fraction } }
                            }
                        }
                    }
                    .disabled(busy || whisperInstalled)
                    Button("Delete model", role: .destructive) {
                        modelToRemove = whisperModel
                        confirmingRemoval = true
                    }
                        .disabled(busy || whisperBytes == 0)
                } else {
                    LabeledContent("On disk", value: "Managed by Apple")
                    LabeledContent("Downloaded languages", value: "\(appleInstalled.count)")
                    Button("Download selected languages") {
                        let chosen = selected.intersection(appleLanguages)
                        run {
                            if chosen.isEmpty {
                                try await ComposerApple.download(language: nil, preferred: [])
                            } else {
                                for language in chosen.sorted() {
                                    try await ComposerApple.download(language: language, preferred: chosen)
                                }
                            }
                        }
                    }
                    .disabled(busy || appleLanguages.isEmpty || (!selected.isEmpty && selected.isDisjoint(with: appleLanguages)))
                    Button("Release Apple downloads") {
                        modelToRemove = nil
                        confirmingRemoval = true
                    }
                        .disabled(busy || appleReserved.isEmpty)
                    Text(Self.sharedModelsNote)
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if busy {
                    if let downloadProgress, downloadProgress < 1 {
                        ProgressView("Downloading model…", value: downloadProgress)
                    } else {
                        ProgressView("Preparing speech models…")
                    }
                }
                if let error { Text(error).foregroundStyle(Theme.failure) }
            }
            Section("Spoken languages") {
                if engine == .whisper {
                    Text("Whisper detects which selected language you speak. Select none to detect any supported language.")
                        .font(.footnote).foregroundStyle(.secondary)
                } else {
                    Text("Apple uses one language at a time. Pick a supported language in the composer before starting a recording.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                TextField("Find a language", text: $search)
                ForEach(Dictation.languageNames.filter { language in
                    (engine == .whisper || appleLanguages.contains(language.code)) &&
                        (search.isEmpty || language.name.localizedStandardContains(search))
                }, id: \.code) { language in
                    Toggle(language.name, isOn: Binding(
                        get: { selected.contains(language.code) },
                        set: { enabled in
                            var updated = selected
                            if enabled { updated.insert(language.code) } else { updated.remove(language.code) }
                            languages = updated.sorted().joined(separator: ",")
                        }
                    ))
                }
                .disabled(busy)
            }
        }
        .formStyle(.grouped)
        .accessibilityIdentifier("dictation-settings")
        .task { await refresh() }
        .onChange(of: whisperModel) {
            error = nil
            refreshWhisper()
        }
        .confirmationDialog(modelToRemove.map { "Delete \($0.title)?" } ?? "Release Apple speech models?",
                            isPresented: $confirmingRemoval, titleVisibility: .visible) {
            if let choice = modelToRemove {
                Button("Delete model", role: .destructive) { run { try ComposerWhisper.removeDownload(choice) } }
            } else {
                Button("Release downloads", role: .destructive) {
                    let reserved = appleReserved
                    run { try await ComposerApple.release(languages: reserved) }
                }
            }
        } message: {
            Text(modelToRemove != nil ? "You can download this model again at any time."
                 : "macOS frees the shared storage when the models are no longer in use.")
        }
    }

    private func refresh() async {
        refreshWhisper()
        appleLanguages = await ComposerApple.supportedLanguages()
        appleInstalled = await ComposerApple.installedLanguages()
        appleReserved = await ComposerApple.reservedLanguages()
    }

    private func refreshWhisper() {
        whisperInstalled = ComposerWhisper.installed(whisperModel)
        whisperBytes = ComposerWhisper.diskBytes(whisperModel)
    }

    private func run(_ action: @escaping @MainActor () async throws -> Void) {
        busy = true
        error = nil
        downloadProgress = nil
        Task {
            do { try await action() } catch { self.error = error.localizedDescription }
            await refresh()
            busy = false
        }
    }
}
