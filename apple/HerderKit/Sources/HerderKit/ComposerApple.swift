import AVFoundation
import Foundation
import Herder
import Speech

/// Apple recognizes one configured locale per transcription. Its assets are managed by the OS.
enum ComposerApple {
    static func supportedLanguages() async -> Set<String> {
        guard SpeechTranscriber.isAvailable else { return [] }
        return Set(await SpeechTranscriber.supportedLocales.compactMap { $0.language.languageCode?.identifier })
    }

    static func locale(language: String?, preferred: Set<String>, current: Locale, supported: [Locale]) -> Locale? {
        let currentLanguage = current.language.languageCode?.identifier
        let allowed = supported.filter {
            guard let code = $0.language.languageCode?.identifier else { return false }
            if let language { return code == language }
            return preferred.isEmpty || preferred.contains(code)
        }.sorted { $0.identifier < $1.identifier }
        if let exact = allowed.first(where: { $0.identifier(.bcp47) == current.identifier(.bcp47) }) { return exact }
        if let regional = allowed.first(where: {
            $0.language.languageCode?.identifier == currentLanguage && $0.language.region == current.language.region
        }) { return regional }
        if let system = allowed.first(where: { $0.language.languageCode?.identifier == currentLanguage }) { return system }
        return language != nil || !preferred.isEmpty ? allowed.first : nil
    }

    private static func transcriber(language: String?, preferred: Set<String>) async throws -> SpeechTranscriber {
        guard SpeechTranscriber.isAvailable, let locale = locale(
            language: language, preferred: preferred, current: .current, supported: await SpeechTranscriber.supportedLocales
        ) else {
            throw HerderError.Local(detail: "Apple Speech Recognition has no supported locale for the selected languages.")
        }
        return SpeechTranscriber(locale: locale, preset: .transcription)
    }

    static func download(language: String?, preferred: Set<String>) async throws {
        let recognizer = try await transcriber(language: language, preferred: preferred)
        try await installIfNeeded(recognizer)
    }

    private static func installIfNeeded(_ recognizer: SpeechTranscriber) async throws {
        if let request = try await AssetInventory.assetInstallationRequest(supporting: [recognizer]) {
            try await request.downloadAndInstall()
        }
    }

    static func installedLanguages() async -> Set<String> {
        Set(await SpeechTranscriber.installedLocales.compactMap { $0.language.languageCode?.identifier })
    }

    static func reservedLanguages() async -> Set<String> {
        Set(await AssetInventory.reservedLocales.compactMap { $0.language.languageCode?.identifier })
    }

    @MainActor
    static func release(languages: Set<String>) async throws {
        guard !Dictation.isActive else {
            throw HerderError.Local(detail: "Finish dictation before releasing speech models.")
        }
        for locale in await AssetInventory.reservedLocales {
            if let code = locale.language.languageCode?.identifier, languages.contains(code) {
                await AssetInventory.release(reservedLocale: locale)
            }
        }
    }

    static func transcribe(_ samples: [Float], language: String?, preferred: Set<String>) async throws -> String {
        try Task.checkCancellation()
        let recognizer = try await transcriber(language: language, preferred: preferred)
        if await AssetInventory.status(forModules: [recognizer]) != .installed {
            try await installIfNeeded(recognizer)
        }
        try Task.checkCancellation()
        guard let modelFormat = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [recognizer]),
              let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000,
                                         channels: 1, interleaved: false),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)),
              let channel = buffer.floatChannelData?[0],
              let converter = AVAudioConverter(from: format, to: modelFormat) else {
            throw HerderError.Local(detail: "Apple Speech Recognition could not read the recording format.")
        }
        samples.withUnsafeBufferPointer { source in
            if let address = source.baseAddress { channel.update(from: address, count: source.count) }
        }
        buffer.frameLength = AVAudioFrameCount(samples.count)
        guard let converted = Dictation.convert(buffer, with: converter) else {
            throw HerderError.Local(detail: "Apple Speech Recognition could not convert the recording.")
        }
        let analyzer = SpeechAnalyzer(modules: [recognizer])
        let input = AsyncStream<AnalyzerInput> { stream in
            stream.yield(AnalyzerInput(buffer: converted))
            stream.finish()
        }
        return try await withTaskCancellationHandler {
            async let words = recognizer.results.reduce(into: "") { $0 += String($1.text.characters) }
            do {
                if let end = try await analyzer.analyzeSequence(input) {
                    try await analyzer.finalizeAndFinish(through: end)
                } else {
                    await analyzer.cancelAndFinishNow()
                }
            } catch {
                await analyzer.cancelAndFinishNow()
                throw error
            }
            return try await words.trimmingCharacters(in: .whitespacesAndNewlines)
        } onCancel: {
            Task { await analyzer.cancelAndFinishNow() }
        }
    }
}
