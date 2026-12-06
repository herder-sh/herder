import Foundation
import Herder
import SwiftUI

extension Fleet {
    /// The demo Welcome offers, for App Review and anyone without a daemon: the demo
    /// fleet as recorded into `Resources/demo.json` (scripts/record-demo.sh), shown with no
    /// profile and no connection. Anything that would reach a daemon says it is a demo.
    static func demo() throws -> Fleet {
        guard let url = Bundle.module.url(forResource: "demo", withExtension: "json") else {
            throw HerderError.Local(detail: "The demo is missing from the app.")
        }
        let fleet = Fleet(client: try Client.openDemo(demo: try String(contentsOf: url, encoding: .utf8)))
        fleet.hearsPings = false
        return fleet
    }
}

extension EnvironmentValues {
    /// Opens the demo; `nil` where there is no demo to open, as inside it.
    @Entry var exploreDemo: (() -> Void)?
}

/// The band across the top of the demo: that it is one, and the way out.
// screen: demo-banner
struct DemoBanner: View {
    let leave: () -> Void

    var body: some View {
        HStack(spacing: Space.p8) {
            Badge("Demo", tone: .info)
            Text("Sample machines and sessions, to look around.")
                .font(Theme.meta)
                .foregroundStyle(Theme.secondary)
                .lineLimit(1)
            Button("Leave Demo", action: leave)
                .buttonStyle(.secondary)
                .controlSize(.small)
                .accessibilityIdentifier("leave-demo")
        }
        // Centred: on the Mac the window's traffic lights sit at its left end.
        .frame(maxWidth: .infinity)
        .padding(.horizontal, Theme.margin)
        .padding(.vertical, Space.p8)
        .background(.ground)
        .overlay(alignment: .bottom) { Theme.stroke.frame(height: 1) }
    }
}
