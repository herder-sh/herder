import SwiftUI

/// Throwaway, for #1514: one suspect off at a time, and what the transcript does, in order.
@MainActor enum Repro {
    static let first = ProcessInfo.processInfo.environment["HERDER_REPRO"] ?? ""
    static var off = first
    static var lines: [String] = []
    static var began = ContinuousClock.now
    static func note(_ line: String) {
        let ms = (ContinuousClock.now - began) / .milliseconds(1)
        lines.append("\(Int(ms)) \(line)")
    }
}

extension View {
    @ViewBuilder func repro<V: View>(_ name: String, @ViewBuilder _ apply: (Self) -> V) -> some View {
        if Repro.off == name { self } else { apply(self) }
    }
}
