import AgentActivity
import AppIntents
import SwiftUI
import WidgetKit

/// herder's controls, for Control Centre, the Lock Screen and the Action button, and the Live
/// Activity one of them shows.
@main
struct HerderControls: WidgetBundle {
    var body: some Widget {
        TalkWithoutOpeningControl()
        TalkToAgentControl()
        AgentLiveActivity()
    }
}

/// Talks to your personal agent without opening herder, also while the iPhone is locked.
struct TalkWithoutOpeningControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "sh.herder.Herder.talk-without-opening") {
            ControlWidgetButton(action: TalkWithoutOpeningIntent()) {
                Label("Talk to your agent", systemImage: "waveform")
            }
        }
        .displayName("Talk to your agent")
        .description("Records without opening herder. Works while your iPhone is locked, for anyone who holds it.")
    }
}

/// Opens herder listening for your personal agent, after Face ID or the passcode.
struct TalkToAgentControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "sh.herder.Herder.talk-to-agent") {
            ControlWidgetButton(action: TalkToAgentIntent()) {
                Label("Open herder and talk", systemImage: "waveform.badge.microphone")
            }
        }
        .displayName("Open herder and talk")
        .description("Unlocks your iPhone and opens herder, listening for your personal agent.")
    }
}

/// What goes on while you talk to your agent from the control, and its answer.
struct AgentLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: AgentActivityAttributes.self) { context in
            AgentActivityView(name: context.attributes.name, state: context.state.shown(stale: context.isStale),
                              button: AgentActivityButton.init)
                .padding(16)
                .activityBackgroundTint(.black.opacity(0.75))
                .activitySystemActionForegroundColor(.white)
                .widgetURL(context.attributes.link)
        } dynamicIsland: { context in
            let state = context.state.shown(stale: context.isStale)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    AgentActivityView(name: context.attributes.name, state: state, button: AgentActivityButton.init)
                }
            } compactLeading: {
                AgentActivityMark(name: context.attributes.name, size: 22)
            } compactTrailing: {
                AgentActivitySymbol(kind: state.kind)
            } minimal: {
                AgentActivitySymbol(kind: state.kind)
            }
            .widgetURL(context.attributes.link)
        }
    }
}

/// The one button of a state.
struct AgentActivityButton: View {
    let action: AgentActivityState.Action

    var body: some View {
        switch action {
        case .send: Button("Send", intent: SendToAgentIntent())
        case .undo: Button("Undo", intent: TakeBackFromAgentIntent())
        }
    }
}
