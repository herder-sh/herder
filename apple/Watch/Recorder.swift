import AVFAudio
import Observation

/// The microphone, recording a spoken reply to a file for the iPhone to turn into text. It
/// records only while the screen that asked shows, and at most a minute.
@MainActor
@Observable
final class Recorder {
    /// How loud the last moments were, oldest first, each from 0 (silence) to 1.
    private(set) var levels: [Float]
    private(set) var recording = false
    @ObservationIgnored private var recorder: AVAudioRecorder?
    @ObservationIgnored private var metering: Task<Void, Never>?

    /// How many moments `levels` holds.
    nonisolated static let moments = 18
    /// The longest reply it records.
    nonisolated static let longest: TimeInterval = 60
    /// Where it records to.
    let file = FileManager.default.temporaryDirectory.appendingPathComponent("reply.m4a")

    init(levels: [Float] = Array(repeating: 0, count: Recorder.moments)) {
        self.levels = levels
    }

    /// Starts recording; why it could not, if it could not.
    func start() async -> String? {
        guard await AVAudioApplication.requestRecordPermission() else {
            return "Allow herder the microphone in Settings on your watch."
        }
        // Speech, small: AAC at 16 kHz, mono, as the iPhone's speech model hears it.
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 16_000, AVNumberOfChannelsKey: 1,
            AVEncoderBitRateKey: 24_000,
        ]
        do {
            try AVAudioSession.sharedInstance().setCategory(.record, mode: .default, options: [])
            try AVAudioSession.sharedInstance().setActive(true)
            let recorder = try AVAudioRecorder(url: file, settings: settings)
            recorder.isMeteringEnabled = true
            guard recorder.record(forDuration: Self.longest) else { throw CocoaError(.fileWriteUnknown) }
            self.recorder = recorder
        } catch {
            release()
            return "The microphone did not start."
        }
        recording = true
        metering = Task { [weak self] in
            while let self, let recorder = self.recorder, recorder.isRecording, !Task.isCancelled {
                recorder.updateMeters()
                // -50 dB and below is silence; 0 dB is as loud as it gets.
                let level = max(0, min(1, (recorder.averagePower(forChannel: 0) + 50) / 50))
                self.levels = Array(self.levels.dropFirst()) + [level]
                try? await Task.sleep(for: .milliseconds(70))
            }
            // A minute is up.
            self?.recording = false
        }
        return nil
    }

    /// Stops recording; what it heard is in `file`.
    func stop() {
        recorder?.stop()
        release()
    }

    /// Stops recording, and throws away what it heard.
    func cancel() {
        recorder?.stop()
        recorder?.deleteRecording()
        release()
    }

    private func release() {
        metering?.cancel()
        metering = nil
        recorder = nil
        recording = false
        try? AVAudioSession.sharedInstance().setActive(false)
    }
}
