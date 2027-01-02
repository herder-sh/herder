import Foundation
import Herder
import SwiftUI
import Testing
#if os(macOS)
import AppKit
import CoreML
#endif
@testable import HerderKit

#if os(macOS)
/// The Mac composer's text view, driven as the keyboard would, without a window.
@MainActor
struct PromptEditorTests {
    final class Box {
        var text = ""
        var submitted = 0
        /// What Tab completes the text to; `nil` while no completion is open.
        var completion: String?
    }

    func editor(_ initial: String) -> (ChipTextView, PromptEditor.Coordinator, Box) {
        let box = Box()
        box.text = initial
        let editor = PromptEditor(
            text: Binding(get: { box.text }, set: { box.text = $0 }), focused: .constant(true),
            images: [], pastes: [], addImages: { _ in "" }, addFiles: { _ in }, addPaste: { _ in "" }, submit: { box.submitted += 1 },
            complete: {
                guard let completion = box.completion else { return false }
                box.text = completion
                return true
            })
        let coordinator = editor.makeCoordinator()
        let view = ChipTextView(usingTextLayoutManager: true)
        view.allowsUndo = true
        coordinator.attach(view)
        coordinator.show(initial, in: view)
        return (view, coordinator, box)
    }

    @Test func shiftEnterAtTheEndContinuesTheListWithTheCaretAfterTheMarker() {
        let (view, coordinator, box) = editor("1. asd")
        coordinator.newline(in: view)
        #expect(box.text == "1. asd\n2. ")
        #expect(view.string == "1. asd\n2. ")
        #expect(view.selectedRange() == NSRange(location: 10, length: 0))
    }

    @Test func shiftEnterOnAnEmptyItemEndsTheList() {
        let (view, coordinator, box) = editor("1. asd\n2. ")
        coordinator.newline(in: view)
        #expect(box.text == "1. asd\n")
        #expect(view.selectedRange() == NSRange(location: 7, length: 0))
    }

    @Test func shiftEnterMidTextBreaksTheLineAtTheCaret() {
        let (view, coordinator, box) = editor("hello world")
        view.setSelectedRange(NSRange(location: 5, length: 0))
        coordinator.newline(in: view)
        #expect(box.text == "hello\n world")
        #expect(view.selectedRange() == NSRange(location: 6, length: 0))
    }

    @Test func undoTakesTheContinuationBack() throws {
        let (view, coordinator, box) = editor("1. asd")
        // A text view's undo manager is its window's.
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 100), styleMask: [], backing: .buffered, defer: true)
        window.contentView = view
        coordinator.newline(in: view)
        let undo = try #require(view.undoManager)
        #expect(undo.canUndo)
        undo.undo()
        #expect(box.text == "1. asd")
        #expect(view.selectedRange() == NSRange(location: 6, length: 0))
    }

    @Test func plainEnterSubmits() {
        let (view, coordinator, box) = editor("send me")
        #expect(coordinator.textView(view, doCommandBy: #selector(NSResponder.insertNewline(_:))))
        #expect(box.submitted == 1)
        #expect(box.text == "send me")
    }

    @Test func tabAcceptsTheOpenCompletion() {
        let (view, coordinator, box) = editor("$dep")
        box.completion = "$deploy "
        #expect(coordinator.textView(view, doCommandBy: #selector(NSResponder.insertTab(_:))))
        #expect(box.text == "$deploy ")
        #expect(box.submitted == 0)
    }

    @Test func tabWithNoCompletionOpenIsLeftToTheTextView() {
        let (view, coordinator, box) = editor("plain")
        #expect(!coordinator.textView(view, doCommandBy: #selector(NSResponder.insertTab(_:))))
        #expect(box.text == "plain")
    }

    /// A pasted image's chip goes in before the binding holds the image; once it does, the chip
    /// draws again, with its thumbnail and size.
    @Test func aChipDrawsAgainOnceItsImageArrives() throws {
        let (view, coordinator, box) = editor("")
        coordinator.insert("[Image #1] ", in: view)
        let before = try #require(view.attributedString().attribute(.attachment, at: 0, effectiveRange: nil) as? ChipAttachment)
        // A 1×1 PNG.
        let png = try #require(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg=="))
        let image = Herder.Image(mediaType: "image/png", data: png)
        coordinator.parent = PromptEditor(
            text: Binding(get: { box.text }, set: { box.text = $0 }), focused: .constant(true),
            images: [image], pastes: [], addImages: { _ in "" }, addFiles: { _ in }, addPaste: { _ in "" }, submit: {}, complete: { false })
        coordinator.refresh(view)
        let after = try #require(view.attributedString().attribute(.attachment, at: 0, effectiveRange: nil) as? ChipAttachment)
        #expect(after !== before)
        #expect(coordinator.chip(after.token).detail != "Zero KB")
    }

    @Test func textAddedAtTheEndKeepsTheCaretAtTheEnd() {
        let (view, coordinator, _) = editor("I said")
        coordinator.show("I said more", in: view)
        #expect(view.selectedRange() == NSRange(location: 11, length: 0))
    }
}
#endif

@MainActor
@Suite(.serialized)
struct DictationTests {
    @Test func deniedMicrophoneSaysWhereToAllowIt() async {
        let dictation = Dictation(authorize: { .microphoneDenied })
        await dictation.start { _ in }?.value
        #expect(!dictation.listening)
        #expect(dictation.error?.localizedCaseInsensitiveContains("microphone") == true)
    }

    @Test func aMicrophoneThatFailsSaysWhyAndTheNextTapStartsAfresh() async throws {
        var attempts = 0
        let dictation = Dictation(prepare: {}, capture: { audio in
            attempts += 1
            if attempts == 1 { throw HerderError.Local(detail: "Microphone in use by another app or a call.") }
            audio.yield(Array(repeating: 0.1, count: 8_000))
            audio.finish()
            return {}
        }, decode: { _, _ in "hello" }, authorize: { .granted })
        await dictation.start { _ in Issue.record("Heard words from a failed microphone") }?.value
        #expect(dictation.error == "Microphone in use by another app or a call.")
        #expect(!dictation.listening && !dictation.transcribing)
        var heard: [String] = []
        await dictation.start { heard.append($0) }?.value
        #expect(attempts == 2)
        #expect(heard == ["hello"])
        #expect(dictation.error == nil)
    }

    @Test func stoppingWhileGettingReadyCancelsTheStart() async {
        var stop: (() -> Void)?
        let dictation = Dictation(prepare: { Issue.record("Started preparing after cancellation") }, authorize: {
            stop?()
            return .granted
        })
        stop = { [weak dictation] in dictation?.stop() }
        await dictation.start { _ in Issue.record("Unexpected transcript") }?.value
        #expect(!dictation.listening)
        #expect(dictation.error == nil)
    }

    @Test func onlyFinalWordsAppendToTheLatestDraft() async throws {
        let (recording, ready) = AsyncStream<Void>.makeStream()
        var draft = "First line"
        var received = 0
        let dictation = Dictation(prepare: {}, capture: { audio in
            audio.yield(Array(repeating: 0.1, count: 8_000))
            ready.yield(())
            return {}
        }, decode: { samples, language in
            #expect(samples.count == 8_000)
            #expect(language == "uk")
            return "  Привіт!  "
        }, authorize: { .granted })
        let task = try #require(dictation.start(language: "uk") {
            received += 1
            draft = Dictation.appending($0, to: draft)
        })
        for await _ in recording { break }
        #expect(dictation.listening)
        #expect(received == 0)
        draft += "\nNew edit"
        dictation.stop()
        await task.value
        #expect(draft == "First line\nNew edit Привіт!")
        #expect(received == 1)
        #expect(!dictation.transcribing)
        #expect(Dictation.appending("Привет", to: "draft\n") == "draft\nПривет")
    }

    /// Asked to, it records while the model still loads; a composer's waits for it.
    @Test func theMicrophoneCanOpenBeforeTheModelLoads() async throws {
        for opensFirst in [true, false] {
            var opened = false, openedBefore = false
            var heard = ""
            let dictation = Dictation(prepare: { openedBefore = opened }, capture: { audio in
                opened = true
                audio.yield(Array(repeating: 0.1, count: 8_000))
                audio.finish()
                return {}
            }, decode: { _, _ in "hello" }, authorize: { .granted })
            await dictation.start(opensFirst: opensFirst) { heard = $0 }?.value
            #expect(openedBefore == opensFirst)
            #expect(heard == "hello")
            #expect(dictation.failure == nil)
        }
    }

    @Test func silenceDoesNotChangeTheDraft() async throws {
        let dictation = Dictation(prepare: {}, capture: { audio in
            audio.yield(Array(repeating: 0, count: 8_000))
            audio.finish()
            return {}
        }, decode: { _, _ in
            Issue.record("Sent silence to the decoder")
            return "Unexpected text"
        }, authorize: { .granted })
        let task = try #require(dictation.start { _ in Issue.record("Applied a silent transcript") })
        await task.value
        #expect(dictation.error == "No speech heard. Try a slightly longer phrase.")
        #expect(dictation.failure == .silence)
        dictation.forgetSilence()
        #expect(dictation.error == nil && dictation.failure == nil)
        #expect(!dictation.listening)
    }

    @Test func cancelledInferenceCannotWriteIntoTheNextDraft() async throws {
        let (recording, ready) = AsyncStream<Void>.makeStream()
        let (inference, started) = AsyncStream<Void>.makeStream()
        var finish: CheckedContinuation<String, Never>?
        let dictation = Dictation(prepare: {}, capture: { audio in
            audio.yield(Array(repeating: 0.1, count: 8_000))
            ready.yield(())
            return {}
        }, decode: { _, language in
            #expect(language == nil)
            return await withCheckedContinuation {
                finish = $0
                started.yield(())
            }
        }, authorize: { .granted })
        let stale = try #require(dictation.start { _ in Issue.record("Applied a cancelled transcript") })
        for await _ in recording { break }
        dictation.stop()
        for await _ in inference { break }
        dictation.cancel()
        let next = try #require(dictation.start { _ in Issue.record("Unexpected transcript") })
        try #require(finish).resume(returning: "Привет")
        await stale.value
        #expect(dictation.listening)
        dictation.cancel()
        await next.value
    }

    @Test func returnStopsRecordingAndWaitsForTheDraftBeforeSending() async throws {
        let (started, ready) = AsyncStream<Void>.makeStream()
        let (decoding, beganDecoding) = AsyncStream<Void>.makeStream()
        var finish: CheckedContinuation<String, Never>?
        var draft = ""
        let dictation = Dictation(prepare: {}, capture: { audio in
            audio.yield(Array(repeating: 0.1, count: 8_000))
            ready.yield(())
            return {}
        }, decode: { _, _ in
            await withCheckedContinuation {
                finish = $0
                beganDecoding.yield(())
            }
        }, authorize: { .granted })
        let recording = try #require(dictation.start { draft = $0 })
        for await _ in started { break }
        #expect(dictation.interceptSubmit())
        #expect(!dictation.listening)

        for await _ in decoding { break }
        #expect(dictation.interceptSubmit())
        #expect(draft.isEmpty)
        try #require(finish).resume(returning: "Проверь тесты.")
        await recording.value
        #expect(draft == "Проверь тесты.")
        #expect(!dictation.interceptSubmit())
    }

    @Test func microphoneShowsAChangingPreviewAndOnlyCommitsTheFinalText() async throws {
        let (started, ready) = AsyncStream<Void>.makeStream()
        var input: Dictation.Samples.Continuation?
        var calls = 0
        var committed: [String] = []
        let dictation = Dictation(prepare: {}, capture: { audio in
            input = audio
            ready.yield(())
            return {}
        }, decode: { _, language in
            #expect(language == nil)
            calls += 1
            switch calls {
            case 1: return "Запусти"
            case 2: return "Запусти тест"
            default: return "Запусти тесты."
            }
        }, authorize: { .granted })
        let recording = try #require(dictation.start { committed.append($0) })
        for await _ in started { break }
        let audio = try #require(input)
        audio.yield(Array(repeating: 0.1, count: 16_000))
        for _ in 0..<100 where dictation.partial != "Запусти" { await Task.yield() }
        #expect(dictation.partial == "Запусти")
        #expect(dictation.waveform.contains { $0 > 0 })
        #expect(committed.isEmpty)

        audio.yield(Array(repeating: 0.1, count: 32_000))
        for _ in 0..<100 where dictation.partial != "Запусти тест" { await Task.yield() }
        #expect(dictation.partial == "Запусти тест")
        #expect(committed.isEmpty)

        dictation.stop()
        await recording.value
        #expect(committed == ["Запусти тесты."])
        #expect(dictation.partial.isEmpty)
        #expect(dictation.waveform.isEmpty)
    }

    @Test func retryUsesTheSameRecordingWithAnExplicitLanguage() async throws {
        let (recording, ready) = AsyncStream<Void>.makeStream()
        let samples = Array(repeating: Float(0.1), count: 8_000)
        var captures = 0
        var results: [String] = []
        let dictation = Dictation(prepare: {}, capture: { audio in
            captures += 1
            audio.yield(samples)
            ready.yield(())
            return {}
        }, decode: { audio, language in
            #expect(audio == samples)
            return language == "ru" ? "Запусти тесты" : "Запустіть тести"
        }, authorize: { .granted })
        let initial = try #require(dictation.start { results.append($0) })
        for await _ in recording { break }
        dictation.stop()
        await initial.value
        #expect(dictation.canRetry)

        let retry = try #require(dictation.retry(language: "ru") { results.append($0) })
        await retry.value
        #expect(captures == 1)
        #expect(results == ["Запустіть тести", "Запусти тесты"])
        dictation.cancel()
        #expect(!dictation.canRetry)
    }

    /// Speech of `seconds` seconds; the first `marked` seconds louder, so a fake engine can tell them apart.
    private static func speech(seconds: Int, marked: Int = 0) -> [[Float]] {
        (0..<seconds).map { Array(repeating: $0 < marked ? 0.2 : 0.1, count: 16_000) }
    }

    @Test(arguments: Dictation.Engine.allCases)
    func aLongDictationKeepsEverythingSaid(engine: Dictation.Engine) async throws {
        let seconds = 150
        var segments: [Int] = []
        var committed: [String] = []
        let dictation = Dictation(prepare: {}, capture: { audio in
            for second in Self.speech(seconds: seconds) { audio.yield(second) }
            audio.finish()
            return {}
        }, decode: { samples, _ in
            // An engine that cannot take more than a minute at a time.
            guard samples.count <= 60 * 16_000 else { throw HerderError.Local(detail: "Request too long") }
            segments.append(samples.count)
            return "\(samples.count)"
        }, authorize: { .granted })
        await dictation.start(engine: engine) { committed.append($0) }?.value
        #expect(dictation.error == nil)
        #expect(committed.count == 1)
        let heard = try #require(committed.first).split(separator: " ").compactMap { Int($0) }
        #expect(heard.reduce(0, +) == seconds * 16_000)
        #expect(heard.count > 1)
        #expect(dictation.canRetry)
    }

    @Test(arguments: Dictation.Engine.allCases)
    func aFailedPartStillDeliversTheRestAndSaysSo(engine: Dictation.Engine) async throws {
        let seconds = 90
        var failed = 0
        var committed: [String] = []
        let dictation = Dictation(prepare: {}, capture: { audio in
            for second in Self.speech(seconds: seconds, marked: 10) { audio.yield(second) }
            audio.finish()
            return {}
        }, decode: { samples, _ in
            if samples.first == 0.2 {
                failed = samples.count
                throw HerderError.Local(detail: "Recognition ended")
            }
            return "\(samples.count)"
        }, authorize: { .granted })
        await dictation.start(engine: engine) { committed.append($0) }?.value
        #expect(committed.count == 1)
        let heard = try #require(committed.first).split(separator: " ").compactMap { Int($0) }
        #expect(failed > 0)
        #expect(heard.reduce(0, +) + failed == seconds * 16_000)
        #expect(dictation.error?.hasPrefix("Part of the dictation could not be transcribed") == true)
    }

    @Test func aSegmentEndsInItsQuietestMoment() {
        var samples = Array(repeating: Float(0.1), count: 30 * 16_000)
        samples.replaceSubrange(24 * 16_000..<(24 * 16_000 + 1_600), with: repeatElement(0, count: 1_600))
        #expect(Dictation.quietestCut(samples) == 24 * 16_000 + 800)
    }

    @Test func nearSilenceDoesNotReachTheRecognizer() async throws {
        let (recording, ready) = AsyncStream<Void>.makeStream()
        let dictation = Dictation(prepare: {}, capture: { audio in
            audio.yield(Array(repeating: 0.0001, count: 8_000))
            ready.yield(())
            return {}
        }, decode: { _, _ in
            Issue.record("Attempted to transcribe silence")
            return "you"
        }, authorize: { .granted })
        let task = try #require(dictation.start { _ in Issue.record("Unexpected transcript") })
        for await _ in recording { break }
        dictation.stop()
        await task.value
        #expect(dictation.error?.contains("No speech heard") == true)
        #expect(!dictation.canRetry)
    }

    /// Hearing nothing is no error: it is said quietly, and forgotten. A blocked microphone is
    /// routine too: secondary text, with the way to the setting that allows it.
    @Test func hearingNothingIsSaidQuietly() async throws {
        let quiet = DictationNotice(failure: .silence, error: "No speech heard.", key: "⌃⇧⌘ Space")
        #expect(quiet.text == "Didn’t catch that. Hold ⌃⇧⌘ Space to try again.")
        #expect(quiet.color == Theme.tertiary)
        #expect(DictationNotice(failure: .silence, error: "No speech heard.").text == "Didn’t catch that. Try again.")
        #expect(DictationNotice.settings != nil)
        for failure in [Dictation.Failure.access, .microphone, .recognition] {
            let notice = DictationNotice(failure: failure, error: "Microphone in use.")
            #expect(notice.color == Theme.secondary && notice.text == "Microphone in use.")
        }
    }

    @Test func noiseWithoutSpeechIsNoWords() {
        #expect(ComposerWhisper.spoken([" [BLANK_AUDIO]"]).isEmpty)
        #expect(ComposerWhisper.spoken([" Merge it.", "[BLANK_AUDIO] ", " Then rest."]) == "Merge it. Then rest.")
    }

    @Test func languageDetectionRanksOnlyTheSelectedLanguages() async throws {
        let logits = try MLMultiArray(shape: [7], dataType: .float32)
        for index in 0..<logits.count { logits[index] = NSNumber(value: index) }
        let result = await ComposerWhisper.LanguageSampler(allowedTokens: [2, 4]).update(
            tokens: [1], logits: logits, logProbs: [0]
        )
        #expect(result.tokens == [1, 4])
    }

    @Test func existingInstallationsKeepAppleAndTheirSystemLanguage() {
        #expect(Dictation.Engine.defaultEngine == .apple)
        #expect(Dictation.Engine.defaultLanguages.isEmpty)
    }

    @Test func applePrefersTheSystemVariantAndRespectsExplicitLanguage() {
        let supported = ["en_US", "en_GB", "fr_FR"].map { Locale(identifier: $0) }
        let current = Locale(identifier: "en_GB")
        #expect(ComposerApple.locale(language: nil, preferred: ["en", "fr"], current: current, supported: supported)?.identifier == "en_GB")
        #expect(ComposerApple.locale(language: "fr", preferred: ["en", "fr"], current: current, supported: supported)?.identifier == "fr_FR")
        let regionalFormat = Locale(identifier: "en_US@rg=uazzzz")
        #expect(ComposerApple.locale(language: nil, preferred: ["en"], current: regionalFormat, supported: supported)?.identifier == "en_US")
        #expect(ComposerApple.locale(language: nil, preferred: ["ru", "uk"], current: current, supported: supported) == nil)
    }

    @Test func whisperChoicesKeepSeparateDownloadsAndTheExistingTurboCache() {
        let models = ComposerWhisper.Model.allCases
        #expect(models.count == 4)
        #expect(Set(models.map(\.cache)).count == models.count)
        #expect(Set(models.map(\.variant)).count == models.count)
        #expect(ComposerWhisper.Model.turbo.cache.lastPathComponent == "whisperkit")
        #expect(ComposerWhisper.Model.turbo.ready.lastPathComponent == "turbo-ready")
        #expect(ComposerWhisper.Model.base.downloadBytes < ComposerWhisper.Model.small.downloadBytes)
        #expect(ComposerWhisper.Model.small.downloadBytes < ComposerWhisper.Model.turbo.downloadBytes)
        #expect(ComposerWhisper.Model.turbo.downloadBytes < ComposerWhisper.Model.large.downloadBytes)
    }

    @Test func modelDiskUsageCountsDownloadedFiles() throws {
        let base = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: base) }
        #expect(ComposerWhisper.bytes(in: base) == 0)
        try Data(repeating: 7, count: 8_192).write(to: base.appending(path: "model.bin"))
        #expect(ComposerWhisper.bytes(in: base) >= 8_192)
    }

    @Test func whisperTranscribesInTheSelectedOrDetectedLanguage() {
        let automatic = ComposerWhisper.options(language: nil)
        #expect(automatic.task == .transcribe)
        #expect(automatic.detectLanguage)
        #expect(automatic.language == nil)
        for code in ["ru", "uk", "en"] {
            #expect(Dictation.languages.contains(code))
            let options = ComposerWhisper.options(language: code)
            #expect(options.task == .transcribe)
            #expect(!options.detectLanguage)
            #expect(options.language == code)
        }
    }

    /// Without these the system refuses the microphone without asking.
    @Test func theAppDeclaresWhatDictationNeeds() throws {
        let apple = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../..").standardized
        let project = try String(contentsOf: apple.appending(path: "project.yml"), encoding: .utf8)
        #expect(project.contains("INFOPLIST_KEY_NSMicrophoneUsageDescription:"))
        let entitlements = try PropertyListSerialization.propertyList(
            from: Data(contentsOf: apple.appending(path: "App/herder.entitlements")), format: nil) as? [String: Any]
        #expect(entitlements?["com.apple.security.device.audio-input"] as? Bool == true)
    }
}

#if os(macOS)
@MainActor
struct PromptEditorMeasureTests {
    @Test func measuringLeavesTheTextViewAlone() {
        let text = NSAttributedString(string: String(repeating: "word ", count: 200), attributes: PromptEditor.attributes)
        let narrow = PromptEditor.height(of: text, width: 200)
        let wide = PromptEditor.height(of: text, width: 800)
        #expect(narrow > wide)
        #expect(wide > 0)
    }
}
#endif
