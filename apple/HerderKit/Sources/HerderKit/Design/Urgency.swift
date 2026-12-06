import SwiftUI

/// How urgent a state is, which sets its colour (`color`) and its tone (`tone`). Only `needsYou`
/// is amber.
enum Urgency {
    case needsYou, failing, running, done, quiet

    var color: Color {
        switch self {
        case .needsYou: Theme.attention
        case .failing: Theme.failure
        case .running: Theme.running
        case .done: Theme.success
        case .quiet: Theme.secondary
        }
    }
}
