import Foundation
import os
import SwiftUI

/// Throwaway, for #1514: switches one suspect off per launch, and ends the app when its main
/// thread has not answered for 40 s.
enum Repro {
    static let off = Set((ProcessInfo.processInfo.environment["HERDER_REPRO"] ?? "").split(separator: ",").map(String.init))

    /// "work": a folded turn's row without what it folds.
    static func trimmed(_ blocks: [TranscriptBlock]) -> [TranscriptBlock] {
        guard off.contains("work") else { return blocks }
        return blocks.map { block in
            guard case .work(let work) = block else { return block }
            return .work(TurnWork(turnId: work.turnId, duration: work.duration, blocks: [], running: work.running))
        }
    }

    private static let beat = OSAllocatedUnfairLock(initialState: Date.now)

    private struct Notes {
        var counts: [String: Int] = [:]
        var first: [String] = []
    }
    private static let notes = OSAllocatedUnfairLock(initialState: Notes())

    /// What the main thread does once it has not answered for 5 s; nothing before, so that
    /// telling does not change how it gets there.
    static func note(_ line: @autoclosure () -> String) {
        guard Date.now.timeIntervalSince(beat.withLock { $0 }) > 5 else { return }
        let line = line()
        notes.withLock {
            $0.counts[line, default: 0] += 1
            if $0.first.count < 400 { $0.first.append(line) }
        }
    }

    @MainActor private static var measuring = false
    /// Each 5 s, how much of it the main thread worked, and its longest turn.
    @MainActor static func measure() {
        guard !measuring else { return }
        measuring = true
        let log = Logger(subsystem: "sh.herder.Herder", category: "transcript")
        var woke = CFAbsoluteTimeGetCurrent(), busy = 0.0, longest = 0.0, turns = 0, began = woke
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.afterWaiting.rawValue, true, 10_000_000) { _, activity in
            let now = CFAbsoluteTimeGetCurrent()
            if activity == .afterWaiting { woke = now; return }
            busy += now - woke; longest = max(longest, now - woke); turns += 1; woke = now
            if now - began >= 5 {
                log.error("REPRO busy \(Int(busy / (now - began) * 100), privacy: .public)% longest \(Int(longest * 1000), privacy: .public)ms turns \(turns, privacy: .public)")
                busy = 0; longest = 0; turns = 0; began = now
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    static let watch: Void = {
        let log = Logger(subsystem: "sh.herder.Herder", category: "transcript")
        Thread.detachNewThread {
            var told = false
            // Seconds this thread ran without the main one answering: a process paused as a whole
            // is not a main thread that is stuck.
            var stuckFor = 0, last = Date.now
            while true {
                DispatchQueue.main.async { beat.withLock { $0 = Date.now } }
                Thread.sleep(forTimeInterval: 1)
                // The script samples the app while this file is there.
                let paused = Date.now.timeIntervalSince(last)
                last = .now
                if paused > 5 { log.error("REPRO paused \(paused, privacy: .public)") }
                let before = stuckFor
                stuckFor = Date.now.timeIntervalSince(beat.withLock { $0 }) > 3 ? stuckFor + 1 : 0
                if stuckFor == 0 && before > 9 { log.error("REPRO recovered after \(before, privacy: .public)") }
                if stuckFor > 0 && stuckFor % 20 == 0 { log.error("REPRO stuck \(stuckFor, privacy: .public)") }
                let stuck = stuckFor > 9
                if stuck != told {
                    told = stuck
                    if stuck { FileManager.default.createFile(atPath: "/tmp/herder-repro-stuck", contents: Data("\(getpid())".utf8)) }
                    else { try? FileManager.default.removeItem(atPath: "/tmp/herder-repro-stuck") }
                }
                if stuckFor > 150 {
                    let (counts, first) = notes.withLock { ($0.counts, $0.first) }
                    for (line, count) in counts.sorted(by: { $0.value > $1.value }).prefix(150) {
                        log.error("REPRO count \(count, privacy: .public) \(line, privacy: .public)")
                    }
                    for (index, line) in first.enumerated() {
                        log.error("REPRO seq \(index, privacy: .public) \(line, privacy: .public)")
                        if index % 50 == 49 { Thread.sleep(forTimeInterval: 0.1) }
                    }
                    log.error("REPRO froze")
                    Thread.sleep(forTimeInterval: 1)
                    exit(99)
                }
            }
        }
    }()
}

extension View {
    @ViewBuilder func repro<V: View>(_ name: String, @ViewBuilder _ apply: (Self) -> V) -> some View {
        if Repro.off.contains(name) { self } else { apply(self) }
    }
}

extension EnvironmentValues {
    /// The transcript row a text is in.
    @Entry var reproRow = "?"
}

#if os(iOS)
import UIKit

extension Repro {
    /// Half a second after the transcript's view changed its height, how far short of its end it is.
    @MainActor static func tellEnd() {
        Timer.scheduledTimer(withTimeInterval: 0.5, repeats: false) { _ in
            MainActor.assumeIsolated {
                func scrolls(_ view: UIView) -> [UIScrollView] {
                    ((view as? UIScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrolls)
                }
                let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
                guard let view = windows.flatMap(scrolls).filter({ !($0 is UITextView) }).max(by: { $0.contentSize.height < $1.contentSize.height }) else { return }
                let short = view.contentSize.height + view.adjustedContentInset.bottom - view.bounds.height - view.contentOffset.y
                Logger(subsystem: "sh.herder.Herder", category: "transcript")
                    .error("REPRO end short=\(Int(short.rounded()), privacy: .public) height=\(Int(view.bounds.height), privacy: .public) content=\(Int(view.contentSize.height), privacy: .public)")
            }
        }
    }
}
#endif
