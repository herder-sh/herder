import Foundation
import os
import SwiftUI

/// Throwaway, for #1514: switches one suspect off per launch, and ends the app when its main
/// thread has not answered for 40 s.
enum Repro {
    static let off = Set((ProcessInfo.processInfo.environment["HERDER_REPRO"] ?? "").split(separator: ",").map(String.init))

    static let watch: Void = {
        let beat = OSAllocatedUnfairLock(initialState: Date.now)
        let log = Logger(subsystem: "sh.herder.Herder", category: "transcript")
        Thread.detachNewThread {
            while true {
                DispatchQueue.main.async { beat.withLock { $0 = Date.now } }
                Thread.sleep(forTimeInterval: 1)
                if Date.now.timeIntervalSince(beat.withLock { $0 }) > 40 {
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
