import CoreML
import Foundation
import Herder
@preconcurrency import WhisperKit

/// The composer shares one local model across windows.
@MainActor
enum ComposerWhisper {
    enum Model: String, CaseIterable {
        case base, small, turbo, large

        static let preferenceKey = "dictationWhisperModel"

        var title: String {
            switch self {
            case .base: "Whisper Base"
            case .small: "Whisper Small"
            case .turbo: "Whisper Large-v3 Turbo"
            case .large: "Whisper Large-v3"
            }
        }

        var summary: String {
            switch self {
            case .base: "Smallest download. Suited to quick prompts and clear speech."
            case .small: "Compact multilingual model with more capacity than Base."
            case .turbo: "A faster version of Large-v3, suited to everyday multilingual dictation."
            case .large: "Full-size multilingual model for accuracy. Uses more storage and may take longer."
            }
        }

        var downloadBytes: Int64 {
            switch self {
            case .base: 147_000_000
            case .small: 217_000_000
            case .turbo: 646_000_000
            case .large: 948_000_000
            }
        }

        var variant: String {
            switch self {
            case .base: "openai_whisper-base"
            case .small: "openai_whisper-small_216MB"
            case .turbo: "openai_whisper-large-v3-v20240930_turbo_632MB"
            case .large: "openai_whisper-large-v3_947MB"
            }
        }

        var cache: URL {
            // Turbo keeps its existing cache. A sibling directory isolates each other model’s
            // weights, tokenizer and partial downloads so its Delete button is model-specific.
            URL.cachesDirectory.appending(path: self == .turbo ? "herder/whisperkit" : "herder/whisperkit-\(rawValue)")
        }

        var folder: URL { cache.appending(path: "models/argmaxinc/whisperkit-coreml/\(variant)") }
        var ready: URL { cache.appending(path: self == .turbo ? "turbo-ready" : "ready") }
    }

    private static var loaded: (choice: Model, model: WhisperKit)?
    private static var loading: (choice: Model, task: Task<Void, Error>)?
    private static var decoding: (id: UUID, task: Task<String, Error>)?

    static func installed(_ choice: Model) -> Bool {
        FileManager.default.fileExists(atPath: choice.ready.path) &&
            FileManager.default.fileExists(atPath: choice.folder.path)
    }

    static func diskBytes(_ choice: Model) -> Int64 {
        bytes(in: choice.cache)
    }

    nonisolated static func bytes(in directory: URL) -> Int64 {
        let keys: Set<URLResourceKey> = [.isRegularFileKey, .totalFileAllocatedSizeKey, .fileSizeKey]
        guard let files = FileManager.default.enumerator(at: directory, includingPropertiesForKeys: Array(keys)) else { return 0 }
        var bytes: Int64 = 0
        for case let file as URL in files {
            guard let values = try? file.resourceValues(forKeys: keys), values.isRegularFile == true else { continue }
            bytes += Int64(values.totalFileAllocatedSize ?? values.fileSize ?? 0)
        }
        return bytes
    }

    static func removeDownload(_ choice: Model) throws {
        guard loading == nil, decoding == nil, !Dictation.isActive else {
            throw HerderError.Local(detail: "Finish dictation or wait for the download before deleting the model.")
        }
        if loaded?.choice == choice { loaded = nil }
        if FileManager.default.fileExists(atPath: choice.cache.path) {
            try FileManager.default.removeItem(at: choice.cache)
        }
    }

    static func prepare(_ choice: Model = .turbo, downloadIfMissing: Bool = false,
                        progress: (@Sendable (Progress) -> Void)? = nil) async throws {
        if let loading {
            guard loading.choice == choice else {
                throw HerderError.Local(detail: "Wait for the other Whisper model to finish preparing.")
            }
            return try await loading.task.value
        }
        if loaded?.choice == choice, installed(choice) { return }
        let wasInstalled = installed(choice)
        guard wasInstalled || downloadIfMissing else {
            throw HerderError.Local(detail: "Download \(choice.title) in Dictation Settings first.")
        }
        guard !downloadIfMissing || !Dictation.isActive else {
            throw HerderError.Local(detail: "Finish dictation before downloading another Whisper model.")
        }
        loaded = nil
        let task = Task {
            let downloaded = wasInstalled ? choice.folder : try await WhisperKit.download(
                variant: choice.variant, downloadBase: choice.cache, progressCallback: progress)
            do {
                // The spectrogram on the CPU rather than WhisperKit's default GPU: iOS refuses GPU
                // work in the background, where a dictation is finished when the app is left.
                let model = try await WhisperKit(WhisperKitConfig(
                    downloadBase: choice.cache, modelFolder: downloaded.path, tokenizerFolder: choice.cache,
                    computeOptions: ModelComputeOptions(melCompute: .cpuOnly),
                    verbose: false, prewarm: false, load: true, download: false))
                try Data().write(to: choice.ready, options: .atomic)
                loaded = (choice, model)
            } catch {
                if wasInstalled { try? FileManager.default.removeItem(at: choice.ready) }
                throw error
            }
        }
        loading = (choice, task)
        defer { loading = nil }
        try await task.value
    }

    /// WhisperKit’s convenience detector returns just the winning token. Restrict the language
    /// decoder’s sampler itself so an unselected language cannot win.
    struct LanguageSampler: TokenSampling {
        let allowedTokens: Set<Int>

        func update(tokens: [Int], logits: MLMultiArray, logProbs: [Float]) async -> SamplingResult {
            let ranked = allowedTokens.filter { $0 >= 0 && $0 < logits.count }.max { first, second in
                let left = logits[first].floatValue
                let right = logits[second].floatValue
                return left == right ? first > second : left < right
            }
            guard let ranked else { return finalize(tokens: tokens, logProbs: logProbs) }
            // The token choice is all the caller uses.
            return SamplingResult(tokens: tokens + [ranked], logProbs: logProbs + [0], completed: true)
        }

        func finalize(tokens: [Int], logProbs: [Float]) -> SamplingResult {
            SamplingResult(tokens: tokens, logProbs: logProbs, completed: true)
        }
    }

    private static func detectLanguage(_ samples: [Float], among languages: Set<String>, model: WhisperKit) async throws -> String {
        guard let tokenizer = model.tokenizer else {
            throw HerderError.Local(detail: "Whisper could not load its language tokenizer.")
        }
        let allowed = Set(languages.compactMap { tokenizer.convertTokenToId("<|\($0)|>") })
            .intersection(tokenizer.allLanguageTokens)
        guard !allowed.isEmpty, let audio = model.audioProcessor.padOrTrim(
            fromArray: samples, startAt: 0, toLength: model.featureExtractor.windowSamples ?? Constants.defaultWindowSamples
        ), let mel = try await model.featureExtractor.logMelSpectrogram(fromAudio: audio),
            let features = try await model.audioEncoder.encodeFeatures(mel) else {
            throw HerderError.Local(detail: "Whisper could not identify a selected language.")
        }
        let input = try model.textDecoder.prepareDecoderInputs(withPrompt: [tokenizer.specialTokens.startOfTranscriptToken])
        let result = try await model.textDecoder.detectLanguage(
            from: features, using: input, sampler: LanguageSampler(allowedTokens: allowed),
            options: DecodingOptions(), temperature: 0
        )
        guard languages.contains(result.language) else {
            throw HerderError.Local(detail: "Whisper could not identify a selected language.")
        }
        return result.language
    }

    static func options(language: String?) -> DecodingOptions {
        DecodingOptions(task: .transcribe, language: language, detectLanguage: language == nil,
                        skipSpecialTokens: true, withoutTimestamps: true, suppressBlank: true,
                        concurrentWorkerCount: 1, chunkingStrategy: .vad)
    }

    static func transcribe(_ samples: [Float], language: String?, preferred: Set<String> = [],
                           choice: Model = .turbo) async throws -> String {
        try Task.checkCancellation()
        let id = UUID()
        let previous = decoding?.task
        let task = Task {
            _ = await previous?.result
            do {
                return try await decode(samples, language: language, preferred: preferred, choice: choice)
            } catch {
                // A model that failed once, as on the GPU in the background, can keep failing for
                // the life of the app: load it afresh for the next try. herder's own errors
                // (no language identified) say nothing about the model.
                if !Task.isCancelled, !(error is CancellationError), !(error is HerderError), loaded?.choice == choice {
                    loaded = nil
                }
                throw error
            }
        }
        decoding = (id, task)
        defer { if decoding?.id == id { decoding = nil } }
        return try await withTaskCancellationHandler {
            try await task.value
        } onCancel: {
            task.cancel()
        }
    }

    private static func decode(_ samples: [Float], language: String?, preferred: Set<String>,
                               choice: Model) async throws -> String {
        try Task.checkCancellation()
        try await prepare(choice)
        try Task.checkCancellation()
        guard let loaded, loaded.choice == choice else {
            throw HerderError.Local(detail: "Load \(choice.title) before transcribing.")
        }
        let model = loaded.model
        var language = language
        if language == nil, !preferred.isEmpty {
            if preferred.count == 1 {
                language = preferred.first
            } else {
                language = try await detectLanguage(samples, among: preferred, model: model)
            }
        }
        try Task.checkCancellation()
        let results = try await model.transcribe(audioArray: samples, decodeOptions: options(language: language))
        return spoken(results.map(\.text))
    }

    /// The words of `texts`. Whisper writes `[BLANK_AUDIO]` where it hears noise and nobody speak,
    /// which the agent's control would send unread.
    static func spoken(_ texts: [String]) -> String {
        texts.map { $0.replacingOccurrences(of: "[BLANK_AUDIO]", with: "").trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }.joined(separator: " ")
    }
}
