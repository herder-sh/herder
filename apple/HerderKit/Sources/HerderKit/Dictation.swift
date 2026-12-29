import AVFoundation
import Herder
import Observation
import Speech
#if os(iOS)
import UIKit
#endif
@preconcurrency import WhisperKit

/// A live transcription preview and one final insertion for the current draft.
@MainActor
@Observable
final class Dictation {
    enum Access: Sendable { case granted, microphoneDenied }

    /// What `error` is about.
    enum Failure { case access, microphone, recognition, silence }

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
    /// A long recording is transcribed in segments of about this length while it is still
    /// being recorded, so no engine meets a length limit and nothing said is ever dropped.
    private static let segmentSamples = 30 * sampleRate
    /// Each segment ends at the quietest moment of its last seconds, so no word is split.
    private static let cutWindow = 10 * sampleRate
    private static let waveformBars = 16
    private static weak var active: Dictation?
    static var isActive: Bool { active != nil }

    private(set) var listening = false
    private(set) var preparingModel = false
    private(set) var transcribing = false
    private(set) var waveform: [Float] = []
    private(set) var partial = ""
    private(set) var error: String?
    @ObservationIgnored private(set) var failure: Failure?
    /// The preview when the last recording ended, for one that ended without its words.
    @ObservationIgnored private(set) var lastPartial = ""
    var canRetry: Bool { recentRecording != nil }

    private struct Recording { let segments: [[Float]]; let decode: Decode }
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
    /// The words of each finished segment of the current recording, once transcribed.
    @ObservationIgnored private var segmentWords: [String?] = []
    @ObservationIgnored private var segmentJob: Task<Void, Never>?

    init(prepare: Prepare? = nil,
         capture: @escaping Capture = Dictation.record,
         decode: Decode? = nil,
         authorize: @escaping @MainActor () async -> Access = Dictation.systemAccess) {
        self.authorize = authorize
        self.prepare = prepare
        self.capture = capture
        self.decode = decode
    }

    /// `opensFirst` records from the start, while the speech model still loads, so that the first
    /// words are heard; else the microphone opens once the model is ready.
    @discardableResult
    func start(language: String? = nil, engine: Engine = .whisper, preferred: Set<String> = [],
               whisperModel: ComposerWhisper.Model = .turbo, opensFirst: Bool = false, heard: @escaping @MainActor (String) -> Void) -> Task<Void, Never>? {
        guard generation == nil else { return nil }
        let prepare: Prepare
        let recognize: Decode
        switch engine {
        case .apple:
            prepare = self.prepare ?? { try await ComposerApple.download(language: language, preferred: preferred) }
            recognize = decode ?? { samples, language in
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
        Self.keepAwake(true)
        let job = Task { [weak self] in
            guard let self else { return }
            await run(id: id, language: language, opensFirst: opensFirst, prepare: prepare, decode: recognize, heard: heard)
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
        failure = nil
        lastPartial = ""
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
            var heardWords: [String] = []
            for segment in recentRecording.segments {
                do {
                    heardWords.append(try await recentRecording.decode(segment, language))
                } catch {
                    if generation == id { self.error = "Speech recognition failed: \(describe(error))" }
                    return
                }
                guard generation == id else { return }
            }
            let words = Self.joined(heardWords)
            if words.isEmpty { fail(.silence, "No speech heard.") } else { heard(words) }
        }
        self.job = job
        return job
    }

    private func run(id: UUID, language: String?, opensFirst: Bool, prepare: Prepare, decode: @escaping Decode,
                     heard: @MainActor (String) -> Void) async {
        defer { if generation == id { reset() } }
        guard generation == id else { return }
        guard await authorize() == .granted else {
            if generation == id { fail(.access, "Allow microphone access for herder in Settings.") }
            return
        }
        guard generation == id else { return }

        do {
            let (stream, audio) = Samples.makeStream()
            if opensFirst { try open(audio) }
            preparingModel = true
            try await prepare()
            guard generation == id else { return }
            preparingModel = false
            if !opensFirst { try open(audio) }

            waveform = Array(repeating: 0, count: Self.waveformBars)
            var current: [Float] = []
            var segments: [[Float]] = []
            var meter: [Float] = []
            var lastPreview = 0
            for await chunk in stream {
                guard generation == id else { return }
                current.append(contentsOf: chunk)
                meter.append(contentsOf: chunk)
                if listening, meter.count >= Self.sampleRate / 20 {
                    let rms = (meter.reduce(Float.zero) { $0 + $1 * $1 } / Float(meter.count)).squareRoot()
                    waveform = Array(waveform.dropFirst()) + [min(1, rms * 10)]
                    meter = []
                }
                // Close a segment and transcribe it now, one at a time, while recording goes on.
                if current.count >= Self.segmentSamples {
                    let cut = Self.quietestCut(current)
                    let segment = Array(current[..<cut])
                    current.removeFirst(cut)
                    lastPreview = 0
                    if Self.hasSpeech(segment) {
                        let index = segments.count
                        segments.append(segment)
                        let previous = segmentJob
                        segmentJob = Task { [weak self] in
                            await previous?.value
                            await self?.transcribe(segment, index: index, id: id, language: language, decode: decode)
                        }
                    }
                }
                // Whisper revises the current draft hypothesis as more audio arrives. Keep at
                // most one preview in flight so inference never blocks microphone collection.
                let interval = lastPreview == 0 ? Self.sampleRate : 2 * Self.sampleRate
                if listening, previewJob == nil, current.count - lastPreview >= interval,
                   Self.hasSpeech(Array(current.suffix(2 * Self.sampleRate))) {
                    lastPreview = current.count
                    previewJob = Task { [weak self, current] in
                        guard let self else { return }
                        await preview(current, id: id, language: language, decode: decode)
                    }
                }
            }
            guard generation == id else { return }
            stop()
            previewJob?.cancel()
            await previewJob?.value
            guard generation == id else { return }
            if current.count >= Self.sampleRate / 4, Self.hasSpeech(current) { segments.append(current) }
            guard !segments.isEmpty else {
                fail(.silence, "No speech heard. Try a slightly longer phrase.")
                return
            }
            await segmentJob?.value
            guard generation == id else { return }

            // Transcribe the last segment, and again any whose turn failed while recording.
            var heardWords: [String] = []
            var failure: Error?
            for (index, segment) in segments.enumerated() {
                if index < segmentWords.count, let words = segmentWords[index] {
                    heardWords.append(words)
                    continue
                }
                do {
                    heardWords.append(try await decode(segment, language))
                } catch {
                    failure = failure ?? error
                }
                guard generation == id else { return }
            }
            let words = Self.joined(heardWords)
            if !words.isEmpty {
                rememberRecording(segments, decode: decode)
                heard(words)
            }
            if let failure {
                let action = words.isEmpty ? "Speech recognition failed" : "Part of the dictation could not be transcribed"
                fail(.recognition, "\(action): \(describe(failure))")
            } else if words.isEmpty {
                fail(.silence, "No speech heard.")
            }
        } catch {
            guard generation == id else { return }
            // The microphone's errors are already plain sentences (`record`).
            fail(preparingModel ? .recognition : .microphone,
                 preparingModel ? "Speech recognition unavailable: \(describe(error))" : describe(error))
        }
    }

    private func open(_ audio: Samples.Continuation) throws {
        let close = try capture(audio)
        stopCapture = {
            close()
            audio.finish()
        }
    }

    /// Forgets that nothing was heard, which asks nothing of the person.
    func forgetSilence() {
        guard failure == .silence else { return }
        failure = nil
        error = nil
    }

    private func fail(_ failure: Failure, _ error: String) {
        self.failure = failure
        self.error = error
    }

    private static func hasSpeech(_ samples: [Float]) -> Bool {
        EnergyVAD(energyThreshold: 0.003).voiceActivity(in: samples).contains(true)
    }

    /// Where to end a segment: the middle of the quietest tenth of a second in its last seconds.
    static func quietestCut(_ samples: [Float]) -> Int {
        let frame = sampleRate / 10
        var cut = samples.count
        var quietest = Float.infinity
        var start = max(0, samples.count - cutWindow)
        while start + frame <= samples.count {
            let energy = samples[start..<start + frame].reduce(Float.zero) { $0 + $1 * $1 }
            if energy < quietest {
                quietest = energy
                cut = start + frame / 2
            }
            start += frame
        }
        return cut
    }

    private func transcribe(_ segment: [Float], index: Int, id: UUID, language: String?, decode: Decode) async {
        guard generation == id, !Task.isCancelled else { return }
        // A failure here is retried once recording ends.
        let words = try? await decode(segment, language)
        guard generation == id, let words else { return }
        if segmentWords.count <= index { segmentWords += Array(repeating: nil, count: index + 1 - segmentWords.count) }
        segmentWords[index] = words
        if listening { partial = Self.joined(segmentWords.compactMap { $0 }) }
    }

    private func preview(_ samples: [Float], id: UUID, language: String?, decode: Decode) async {
        defer { if generation == id { previewJob = nil } }
        guard generation == id, listening, !Task.isCancelled else { return }
        let words = try? await decode(samples, language).trimmingCharacters(in: .whitespacesAndNewlines)
        guard generation == id, listening, !Task.isCancelled, let words, !words.isEmpty else { return }
        partial = Self.joined(segmentWords.compactMap { $0 } + [words])
    }

    private static func joined(_ words: [String]) -> String {
        words.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }.joined(separator: " ")
    }

    private func rememberRecording(_ segments: [[Float]], decode: @escaping Decode) {
        recentRecording = Recording(segments: segments, decode: decode)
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

    /// Return or Send finishes dictation; whether its words are still to come, so the send
    /// must wait until `transcribing` ends and they are in the draft.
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
        Self.keepAwake(false)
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
        lastPartial = partial
        partial = ""
        stopCapture?()
        stopCapture = nil
        job = nil
        segmentJob?.cancel()
        segmentJob = nil
        segmentWords = []
        if listening { Self.keepAwake(false) }
        listening = false
        preparingModel = false
        transcribing = false
        if Self.active === self { Self.active = nil }
    }

    /// The phone must not lock itself during a long dictation: that would end it.
    private static func keepAwake(_ awake: Bool) {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = awake
        #endif
    }

    static func appending(_ words: String, to draft: String) -> String {
        let separator = draft.last?.isWhitespace == false ? " " : ""
        return draft + separator + words
    }

    /// Opens the microphone afresh: a new audio session setup and a new engine every time, so
    /// nothing a call, another app or a route change did to the last one carries over. Throws
    /// a plain sentence the composer shows as it is.
    private static func record(_ audio: Samples.Continuation) throws -> (() -> Void) {
        #if os(iOS)
        return try record(audio, closing: openSession())
        #else
        return try record(audio, closing: {})
        #endif
    }

    #if os(iOS)
    /// Has the iPhone's audio session record, which records nothing itself; what is returned
    /// ends that. `mixing` leaves other apps' sound playing.
    static func openSession(mixing: Bool = false) throws -> (() -> Void) {
        let session = AVAudioSession.sharedInstance()
        let previous = (session.category, session.mode, session.categoryOptions)
        var activated = false
        func restoreSession() {
            if activated { try? session.setActive(false, options: .notifyOthersOnDeactivation) }
            try? session.setCategory(previous.0, mode: previous.1, options: previous.2)
        }
        do {
            if mixing {
                try session.setCategory(.playAndRecord, mode: .default, options: .mixWithOthers)
            } else {
                try session.setCategory(.record, mode: .default, options: [])
            }
            try session.setActive(true)
            activated = true
        } catch {
            restoreSession()
            throw HerderError.Local(detail: session.isInputAvailable
                ? "Microphone in use by another app or a call. Try again when it ends."
                : "No microphone available.")
        }
        return restoreSession
    }
    #endif

    /// Opens the microphone in a session that records already, which `closing` ends with it.
    static func record(_ audio: Samples.Continuation, closing restoreSession: @escaping () -> Void) throws -> (() -> Void) {
        // Made only once the session records: an input node made earlier keeps the format of
        // the route it was made on, and can report a dead one (0 Hz) after a call.
        let engine = AVAudioEngine()
        let input = engine.inputNode
        var tapped = false
        do {
            let microphone = input.outputFormat(forBus: 0)
            guard microphone.sampleRate > 0, microphone.channelCount > 0 else {
                throw HerderError.Local(detail: "Microphone unavailable. Another app may be using it.")
            }
            guard let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: Double(sampleRate),
                                             channels: 1, interleaved: false),
                  let converter = AVAudioConverter(from: microphone, to: format) else {
                throw HerderError.Local(detail: "The microphone’s audio format is not supported.")
            }
            // The converter belongs to the audio tap after installation.
            input.installTap(onBus: 0, bufferSize: 1024, format: microphone) { @Sendable buffer, _ in
                guard let converted = Self.convert(buffer, with: converter),
                      let data = converted.floatChannelData?[0], converted.frameLength > 0 else { return }
                audio.yield(Array(UnsafeBufferPointer(start: data, count: Int(converted.frameLength))))
            }
            tapped = true
            do {
                try engine.start()
            } catch {
                throw HerderError.Local(detail: "The microphone could not start. Another app may be using it.")
            }
        } catch {
            if tapped { input.removeTap(onBus: 0) }
            restoreSession()
            throw error
        }
        // Whatever stops the engine under it ends the recording, which is then transcribed:
        // a new route (headphones in or out) or input device, an interruption (a call, another
        // app taking the microphone), or the system's audio services restarting.
        var observers: [any NSObjectProtocol] = []
        observers.append(NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { _ in audio.finish() })
        #if os(iOS)
        observers.append(NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification, object: AVAudioSession.sharedInstance(), queue: nil
        ) { notification in
            if notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.began.rawValue {
                audio.finish()
            }
        })
        observers.append(NotificationCenter.default.addObserver(
            forName: AVAudioSession.mediaServicesWereResetNotification, object: AVAudioSession.sharedInstance(), queue: nil
        ) { _ in audio.finish() })
        #endif
        let registered = observers
        return {
            registered.forEach { NotificationCenter.default.removeObserver($0) }
            engine.stop()
            input.removeTap(onBus: 0)
            restoreSession()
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
