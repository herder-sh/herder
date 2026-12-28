#if canImport(SwiftUI)
import SwiftUI

/// Talking to your agent from outside herder, as the Lock Screen shows it, and the Dynamic
/// Island opened up. `button` makes the button for what can be done now.
// screen: agent-activity
public struct AgentActivityView<Buttons: View>: View {
    let name: String
    let state: AgentActivityState
    let button: (AgentActivityState.Action) -> Buttons

    public init(name: String, state: AgentActivityState, @ViewBuilder button: @escaping (AgentActivityState.Action) -> Buttons) {
        self.name = name
        self.state = state
        self.button = button
    }

    public var body: some View {
        HStack(alignment: .top, spacing: 12) {
            AgentActivityMark(name: name, size: 28)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(state.title).font(.headline).foregroundStyle(state.kind == .failed ? Color.orange : .white)
                    Spacer(minLength: 8)
                    AgentActivitySymbol(kind: state.kind)
                }
                if let text = state.text {
                    Text(text)
                        .font(.subheadline)
                        .lineLimit(state.kind == .answer ? 4 : 3)
                        // The latest words, once they are more than fit.
                        .truncationMode(state.kind == .answer ? .tail : .head)
                        .foregroundStyle(.white.opacity(0.9))
                        // Hidden where the system hides what is private.
                        .privacySensitive()
                }
                if let hint = state.hint {
                    Text(hint).font(.footnote).foregroundStyle(.white.opacity(0.6))
                }
                if let action = state.action {
                    button(action).font(.subheadline.weight(.semibold)).padding(.top, 4)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The agent's letter in a disc.
public struct AgentActivityMark: View {
    let name: String
    let size: CGFloat

    public init(name: String, size: CGFloat) {
        self.name = name
        self.size = size
    }

    public var body: some View {
        Circle().fill(.white)
            .frame(width: size, height: size)
            .overlay {
                Text(name.prefix(1).uppercased())
                    .font(.system(size: size * 0.48, weight: .bold))
                    .foregroundStyle(.black)
            }
            .accessibilityHidden(true)
    }
}

/// What goes on, as a symbol: the Dynamic Island's right end.
public struct AgentActivitySymbol: View {
    let kind: AgentActivityState.Kind

    public init(kind: AgentActivityState.Kind) { self.kind = kind }

    public var body: some View {
        let (symbol, colour, label): (String, Color, String) = switch kind {
        case .listening: ("mic.fill", .red, "Listening")
        case .working: ("ellipsis", .white.opacity(0.6), "Working")
        case .answer: ("text.bubble.fill", .white, "Answered")
        case .ended: ("checkmark", .white.opacity(0.6), "Done")
        case .failed: ("exclamationmark.triangle.fill", .orange, "Needs a look")
        }
        Image(systemName: symbol).foregroundStyle(colour).accessibilityLabel(label)
    }
}
#endif
