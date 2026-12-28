import AppIntents
#if !HERDER_CONTROLS
import HerderKit
#endif

// What the controls and the Live Activity (apple/Controls) do. In the app and in the extension
// both: iOS performs each in the app, and only when both have it. The extension has no HerderKit,
// and performs nothing.

/// herder opens listening for your personal agent. Opening it asks for Face ID or the passcode on
/// a locked iPhone, so nothing is recorded before.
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

#if os(iOS)
/// Talks to your personal agent without opening herder, on a locked iPhone too: it records while
/// its Live Activity shows, and sends what you said (`AgentControl`). Run again, it ends the
/// recording, or takes back what it just sent. Where it cannot record it opens herder, listening.
///
/// Not discoverable: Siri and the Shortcuts app do not offer it, so nobody can give your agent
/// orders on your locked iPhone unless you added the control.
struct TalkWithoutOpeningIntent: AudioRecordingIntent, LiveActivityIntent {
    static var title: LocalizedStringResource { "Talk to your agent" }
    static var description: IntentDescription {
        IntentDescription("Records what you say to your personal agent without opening herder.")
    }
    static var isDiscoverable: Bool { false }
    static var authenticationPolicy: IntentAuthenticationPolicy { .alwaysAllowed }
    static var supportedModes: IntentModes { [.background, .foreground(.dynamic)] }

    @MainActor
    func perform() async throws -> some IntentResult {
        #if !HERDER_CONTROLS
        do {
            try await AgentControl.shared.press()
        } catch AgentControl.NeedsApp.listening {
            // The app in front, or its microphone's own card, has what is said.
            return .result()
        } catch is AgentControl.NeedsApp {
            // iOS asks for Face ID or the passcode on a locked iPhone.
            if systemContext.currentMode == .background { try await continueInForeground(alwaysConfirm: false) }
            ShortcutActions.talkToAgent()
        }
        #endif
        return .result()
    }
}

/// The Live Activity's Send: ends the recording. On a locked iPhone iOS asks for Face ID or the
/// passcode before any of its buttons.
struct SendToAgentIntent: LiveActivityIntent {
    static var title: LocalizedStringResource { "Send to your agent" }
    static var isDiscoverable: Bool { false }

    @MainActor
    func perform() async throws -> some IntentResult {
        #if !HERDER_CONTROLS
        AgentControl.shared.send()
        #endif
        return .result()
    }
}

/// The Live Activity's Undo, in the two seconds before what was said goes.
struct TakeBackFromAgentIntent: LiveActivityIntent {
    static var title: LocalizedStringResource { "Take back what you told your agent" }
    static var isDiscoverable: Bool { false }

    @MainActor
    func perform() async throws -> some IntentResult {
        #if !HERDER_CONTROLS
        AgentControl.shared.undo()
        #endif
        return .result()
    }
}
#endif
