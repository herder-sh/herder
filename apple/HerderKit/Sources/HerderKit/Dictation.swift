import AVFoundation
import Herder
import Observation
import Speech
@preconcurrency import WhisperKit

/// A live transcription preview and one final insertion for the current draft.
@MainActor
@Observable
final class Dictation {
    enum Access: Sendable { case granted, microphoneDenied }

    enum Engine: String, CaseIterable {
        case apple, whisper
        static let preferenceKey = "dictationEngine"
        static let languagePreferenceKey = "dictationPreferredLanguages"
        static let defaultEngine: Self = .apple
        static let defaultLanguages = ""

        var title: String {
            switch self {
            case .apple: "Apple Speech Recognition"
            case .whisper: "Whisper"
            }
        }
    }

    /// Freeze the engine and language choices for both passes of a recording and its retry.
    typealias Decode = @MainActor ([Float], String?) async throws -> String
    typealias Prepare = @MainActor () async throws -> Void

    typealias Samples = AsyncStream<[Float]>
    typealias Capture = @MainActor (Samples.Continuation) throws -> (() -> Void)

    static let languages = Constants.languageCodes
    static let languageNames: [(code: String, name: String)] = languages
        .map { (code: $0, name: Locale.current.localizedString(forLanguageCode: $0) ?? $0) }
        .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    private static let sampleRate = 16_000
    private static let maximumSamples = 120 * sampleRate
    private static let waveformBars = 16
    private static weak var active: Dictation?
    static var isActive: Bool { active != nil }

    private(set) var listening = false
    private(set) var preparingModel = false
    private(set) var transcribing = false
    private(set) var waveform: [Float] = []
    private(set) var partial = ""
    private(set) var error: String?
    var canRetry: Bool { recentRecording != nil }

    private struct Recording { let samples: [Float]; let decode: Decode }
    private var recentRecording: Recording?

    @ObservationIgnored private let authorize: @MainActor () async -> Access
    @ObservationIgnored private let prepare: Prepare?
    @ObservationIgnored private let capture: Capture
    @ObservationIgnored private let decode: Decode?
    @ObservationIgnored private var generation: UUID?
    @ObservationIgnored private var job: Task<Void, Never>?
    @ObservationIgnored private var previewJob: Task<Void, Never>?
    @ObservationIgnored private var stopCapture: (() -> Void)?
    @ObservationIgnored private var forgetTask: Task<Void, Never>?

    init(prepare: Prepare? = nil,
         capture: @escaping Capture = Dictation.record,
         decode: Decode? = nil,
         authorize: @escaping @MainActor () async -> Access = Dictation.systemAccess) {
        self.authorize = authorize
        self.prepare = prepare
        self.capture = capture
        self.decode = decode
    }

    @discardableResult
    func start(language: String? = nil, engine: Engine = .whisper, preferred: Set<String> = [],
               whisperModel: ComposerWhisper.Model = .turbo, heard: @escaping @MainActor (String) -> Void) -> Task<Void, Never>? {
        guard generation == nil else { return nil }
        let prepare: Prepare
        let recognize: Decode
        switch engine {
        case .apple:
            prepare = { try await ComposerApple.download(language: language, preferred: preferred) }
            recognize = { samples, language in
                try await ComposerApple.transcribe(samples, language: language, preferred: preferred)
            }
        case .whisper:
            prepare = self.prepare ?? { try await ComposerWhisper.prepare(whisperModel) }
            recognize = decode ?? { samples, language in
                try await ComposerWhisper.transcribe(samples, language: language, preferred: preferred, choice: whisperModel)
            }
        }
        forgetRecording()
        let id = begin()
        listening = true
        let job = Task { [weak self] in
            guard let self else { return }
            await run(id: id, language: language, prepare: prepare, decode: recognize, heard: heard)
        }
        self.job = job
        return job
    }

    private func begin() -> UUID {
        Self.active?.cancel()
        Self.active = self
        let id = UUID()
        generation = id
        error = nil
        return id
    }

    /// Re-decode the recent audio without reopening the microphone.
    @discardableResult
    func retry(language: String, heard: @escaping @MainActor (String) -> Void) -> Task<Void, Never>? {
        guard generation == nil, let recentRecording else { return nil }
        let id = begin()
        transcribing = true
        let job = Task { [weak self] in
            guard let self else { return }
            defer { if generation == id { reset() } }
            do {
                try await deliver(recentRecording.samples, id: id, language: language, decode: recentRecording.decode, heard: heard)
            } catch {
                if generation == id { self.error = "Dictation failed: \(error.localizedDescription)" }
            }
        }
        self.job = job
        return job
    }

    private func run(id: UUID, language: String?, prepare: Prepare, decode: @escaping Decode, heard: @MainActor (String) -> Void) async {
        defer { if generation == id { reset() } }
        guard generation == id else { return }
        guard await authorize() == .granted else {
            if generation == id { error = "Allow microphone access for herder in Settings." }
            return
        }
        guard generation == id else { return }

        do {
            preparingModel = true
            try await prepare()
            guard generation == id else { return }
            preparingModel = false

            let (stream, audio) = Samples.makeStream()
            let close = try capture(audio)
            stopCapture = {
                close()
                audio.finish()
            }

            waveform = Array(repeating: 0, count: Self.waveformBars)
            var samples: [Float] = []
            var lastPreview = 0
            var lastMeter = 0
            for await chunk in stream {
                guard generation == id else { return }
                let remaining = Self.maximumSamples - samples.count
                samples.append(contentsOf: chunk.prefix(remaining))
                if samples.count == Self.maximumSamples {
                    stop()
                    break
                }
                if listening, samples.count - lastMeter >= Self.sampleRate / 20 {
                    let recent = samples.suffix(samples.count - lastMeter)
                    let rms = (recent.reduce(Float.zero) { $0 + $1 * $1 } / Float(recent.count)).squareRoot()
                    waveform = Array(waveform.dropFirst()) + [min(1, rms * 10)]
                    lastMeter = samples.count
                }
                // Whisper revises the current draft hypothesis as more audio arrives. Keep at
                // most one preview in flight so inference never blocks microphone collection.
                let interval = lastPreview == 0 ? Self.sampleRate : 2 * Self.sampleRate
                if listening, previewJob == nil, samples.count - lastPreview >= interval,
                   Self.hasSpeech(Array(samples.suffix(2 * Self.sampleRate))) {
                    lastPreview = samples.count
                    previewJob = Task { [weak self, samples] in
                        guard let self else { return }
                        await preview(samples, id: id, language: language, decode: decode)
                    }
                }
            }
            guard generation == id else { return }
            stop()
            previewJob?.cancel()
            await previewJob?.value
            guard generation == id else { return }
            guard samples.count >= Self.sampleRate / 4, Self.hasSpeech(samples) else {
                error = "No speech heard. Try a slightly longer phrase."
                return
            }

            try await deliver(samples, id: id, language: language, decode: decode) { words in
                rememberRecording(samples, decode: decode)
                heard(words)
            }
        } catch {
            guard generation == id else { return }
            let action = preparingModel ? "The speech model could not be prepared" : "Dictation failed"
            self.error = "\(action): \(error.localizedDescription)"
        }
    }

    private static func hasSpeech(_ samples: [Float]) -> Bool {
        EnergyVAD(energyThreshold: 0.003).voiceActivity(in: samples).contains(true)
    }

    private func preview(_ samples: [Float], id: UUID, language: String?, decode: Decode) async {
        defer { if generation == id { previewJob = nil } }
        guard generation == id, listening, !Task.isCancelled else { return }
        let words = try? await decode(samples, language).trimmingCharacters(in: .whitespacesAndNewlines)
        guard generation == id, listening, !Task.isCancelled, let words, !words.isEmpty else { return }
        partial = words
    }

    private func deliver(_ samples: [Float], id: UUID, language: String?, decode: Decode,
                         heard: @MainActor (String) -> Void) async throws {
        let words = try await decode(samples, language).trimmingCharacters(in: .whitespacesAndNewlines)
        guard generation == id else { return }
        if words.isEmpty {
            error = "No speech heard."
        } else {
            heard(words)
        }
    }

    private func rememberRecording(_ samples: [Float], decode: @escaping Decode) {
        recentRecording = Recording(samples: samples, decode: decode)
        forgetTask = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(60)) } catch { return }
            self?.forgetRecording()
        }
    }

    func forgetRecording() {
        forgetTask?.cancel()
        forgetTask = nil
        recentRecording = nil
    }

    /// Return finishes dictation. Sending waits for a separate press after the draft is ready.
    func interceptSubmit() -> Bool {
        if listening {
            stop()
            return true
        }
        return transcribing
    }

    /// While recording, finish and decode. While preparing, cancel the start.
    func stop() {
        guard listening else { return }
        guard let close = stopCapture else {
            cancel()
            return
        }
        listening = false
        waveform = []
        transcribing = true
        stopCapture = nil
        close()
    }

    func cancel() {
        job?.cancel()
        forgetRecording()
        reset()
    }

    private func reset() {
        generation = nil
        previewJob?.cancel()
        previewJob = nil
        waveform = []
        partial = ""
        stopCapture?()
        stopCapture = nil
        job = nil
        listening = false
        preparingModel = false
        transcribing = false
        if Self.active === self { Self.active = nil }
    }

    static func appending(_ words: String, to draft: String) -> String {
        let separator = draft.last?.isWhitespace == false ? " " : ""
        return draft + separator + words
    }

    private static func record(_ audio: Samples.Continuation) throws -> (() -> Void) {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        let previous = (session.category, session.mode, session.categoryOptions)
        var activated = false
        func restoreSession() {
            if activated { try? session.setActive(false, options: .notifyOthersOnDeactivation) }
            try? session.setCategory(previous.0, mode: previous.1, options: previous.2)
        }
        #endif
        let engine = AVAudioEngine()
        let input = engine.inputNode
        var tapped = false
        do {
            #if os(iOS)
            try session.setCategory(.record, mode: .default, options: [])
            try session.setActive(true)
            activated = true
            #endif
            let microphone = input.outputFormat(forBus: 0)
            guard microphone.sampleRate > 0, microphone.channelCount > 0,
                  let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(sampleRate),
                                             channels: 1, interleaved: false),
                  let converter = AVAudioConverter(from: microphone, to: format) else {
                throw HerderError.Local(detail: "The microphone’s audio format is unavailable.")
            }
            // The converter belongs to the audio tap after installation.
            input.installTap(onBus: 0, bufferSize: 1024, format: microphone) { @Sendable buffer, _ in
                guard let converted = Self.convert(buffer, with: converter),
                      let data = converted.floatChannelData?[0], converted.frameLength > 0 else { return }
                audio.yield(Array(UnsafeBufferPointer(start: data, count: Int(converted.frameLength))))
            }
            tapped = true
            try engine.start()
        } catch {
            if tapped { input.removeTap(onBus: 0) }
            #if os(iOS)
            restoreSession()
            #endif
            throw error
        }
        #if os(iOS)
        let interruption = NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification,
                                                                  object: session, queue: nil) { notification in
            if notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue {
                audio.finish()
            }
        }
        #endif
        return {
            #if os(iOS)
            NotificationCenter.default.removeObserver(interruption)
            #endif
            engine.stop()
            input.removeTap(onBus: 0)
            #if os(iOS)
            restoreSession()
            #endif
        }
    }

    /// The microphone's buffer in the format the speech model takes.
    nonisolated static func convert(_ buffer: AVAudioPCMBuffer, with converter: AVAudioConverter) -> AVAudioPCMBuffer? {
        let ratio = converter.outputFormat.sampleRate / converter.inputFormat.sampleRate
        let capacity = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up))
        guard let converted = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: capacity) else { return nil }
        // The converter pulls from this buffer synchronously during convert(to:error:withInputFrom:).
        nonisolated(unsafe) var given = false
        nonisolated(unsafe) let source = buffer
        var failure: NSError?
        converter.convert(to: converted, error: &failure) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return source
        }
        return failure == nil ? converted : nil
    }

    /// The words spoken in the recording at `file`, as the watch sends a reply spoken on it:
    /// watchOS has no speech recognition of its own.
    nonisolated static func transcribe(_ file: URL) async throws -> String {
        guard SpeechTranscriber.isAvailable,
              let locale = await SpeechTranscriber.supportedLocale(equivalentTo: .current) else {
            throw HerderError.Local(detail: "speech recognition is not available for this language")
        }
        let transcriber = SpeechTranscriber(locale: locale, preset: .transcription)
        if let install = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
            try await install.downloadAndInstall()
        }
        async let words = transcriber.results.reduce(into: "") { text, result in
            text += String(result.text.characters)
        }
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let audio = try AVAudioFile(forReading: file)
        if let end = try await analyzer.analyzeSequence(from: audio) {
            try await analyzer.finalizeAndFinish(through: end)
        } else {
            await analyzer.cancelAndFinishNow()
        }
        return try await words.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Asks for the microphone. Off the main actor: the system answers on a queue of its own.
    nonisolated static func systemAccess() async -> Access {
        await AVCaptureDevice.requestAccess(for: .audio) ? .granted : .microphoneDenied
    }
}
