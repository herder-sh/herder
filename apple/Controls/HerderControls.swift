import AppIntents
import SwiftUI
import WidgetKit

/// herder's controls, for Control Centre, the Lock Screen and the Action button.
@main
struct HerderControls: WidgetBundle {
    var body: some Widget {
        TalkToAgentControl()
    }
}

/// Opens herder listening for your personal agent.
struct TalkToAgentControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "sh.herder.Herder.talk-to-agent") {
            ControlWidgetButton(action: TalkToAgentIntent()) {
                Label("Talk to your agent", systemImage: "waveform")
            }
        }
        .displayName("Talk to your agent")
        .description("Opens herder, listening for your personal agent.")
    }
}
