import AppIntents
#if !HERDER_CONTROLS
import HerderKit
#endif

/// herder opens listening for your personal agent. Opening it asks for Face ID or the passcode on
/// a locked iPhone, so nothing is recorded before.
///
/// In the app and in the extension with the control, both: iOS opens the app and performs it
/// there. The extension has no HerderKit, and performs nothing.
struct TalkToAgentIntent: AppIntent {
    static var title: LocalizedStringResource { "Talk to your agent" }
    static var description: IntentDescription {
        IntentDescription("Opens herder, listening for your personal agent.")
    }
    static var openAppWhenRun: Bool { true }

    @MainActor
    func perform() async throws -> some IntentResult {
        #if !HERDER_CONTROLS
        ShortcutActions.talkToAgent()
        #endif
        return .result()
    }
}
