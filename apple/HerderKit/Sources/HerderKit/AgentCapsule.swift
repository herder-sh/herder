import Herder
import SwiftUI

/// What the person says to their agent, as they say it, and what became of it (`AgentVoice`):
/// under the Mac's menu bar, over whatever app is in front, or over the iPhone's page.
// screen: agent-voice
struct AgentCapsule: View {
    let voice: AgentVoice
    /// The agent's name.
    let name: String
    /// The key that talks to it, or `nil` for none.
    let key: String?
    /// Over herder's own page on the iPhone and iPad: as wide as fits, with buttons for what the
    /// Mac's keys do.
    var inApp = false
    /// The key that adds the image on the clipboard, while there is one.
    var pasteKey: String?
    let act: (Act) -> Void

    enum Act { case openChat, openHerder, openSettings, reply, attach, login(Bool) }

    static let width: CGFloat = 440
    @State private var targeted = false

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            AgentMark(name: name, size: 26)
            VStack(alignment: .leading, spacing: Space.p6) { content }
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(Space.p12)
        .frame(width: inApp ? nil : Self.width)
        .frame(maxWidth: Self.width)
        .surface(radius: Radius.xl, fill: Theme.sheet, border: targeted ? Theme.accent : Theme.strokeStrong)
        .floating()
        .modifier(ImageDrop(takes: !inApp && voice.state == .listening, targeted: $targeted, add: voice.add))
        .onHover { voice.hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-voice")
    }

    @ViewBuilder private var content: some View {
        switch voice.state {
        case .idle: EmptyView()
        case .listening: listening
        case .finishing:
            words
            pictures
            hint("Finishing…")
            // The first time, the speech model may still be on its way.
            buttons { Button("Cancel") { voice.cancel() }.buttonStyle(.secondary) }
        case .sent(let answered):
            row(answered ? "Answered \(name)" : "Sent to \(name)") {
                if voice.canUndo { Button("Undo") { voice.undo() }.buttonStyle(.secondary) }
            }
        case .takenBack: headline("Taken back. Nothing was sent.")
        case .cancelled: headline("Cancelled. Nothing was sent.")
        case .silent: headline("No speech heard. Nothing was sent.")
        case .answer(let answer):
            Text(AgentVoice.brief(answer)).font(Theme.body).foregroundStyle(Theme.text).lineLimit(4)
            buttons {
                Button("Reply") { act(.reply) }.buttonStyle(.primary)
                Button("Open chat") { act(.openChat) }.buttonStyle(.secondary)
            }
        case .problem(let problem): self.problem(problem)
        case .askLogin:
            headline("Open herder when you log in?")
            hint("The key works only while herder runs.")
            buttons {
                Button("Open at login") { act(.login(true)) }.buttonStyle(.primary)
                Button("Not now") { act(.login(false)) }.buttonStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var listening: some View {
        if let question = voice.question {
            Text(AgentVoice.brief(question.text)).font(Theme.body).foregroundStyle(Theme.attention).lineLimit(3)
        }
        HStack(alignment: .top, spacing: Space.p12) {
            words
            Spacer(minLength: 0)
            AgentWaveform(levels: voice.dictation.waveform)
        }
        pictures
        if let page = voice.page {
            AgentPageLabel(page: AgentPage(name: page) { voice.dropPage() })
        }
        if inApp {
            buttons {
                Button("Cancel") { voice.cancel() }.buttonStyle(.secondary)
                Spacer(minLength: 0)
                Button("Send") { voice.finish() }.buttonStyle(.primary)
            }
        } else {
            HStack(alignment: .bottom, spacing: Space.p12) {
                VStack(alignment: .leading, spacing: Space.p2) {
                    hint(key.map { voice.tapped ? "Tap \($0) to send · Esc cancels" : "Let go to send · Esc cancels" } ?? "Esc cancels")
                    if let pasteKey { hint("\(pasteKey) adds the image you copied") }
                }
                Spacer(minLength: 0)
                IconButton(symbol: "plus", help: "Attach images (or paste or drop them)") { act(.attach) }
                    .controlSize(.small)
                    .accessibilityIdentifier("agent-voice-attach")
            }
        }
        // With no key held, as from the line's microphone, a button ends the words too.
        if voice.tapped, !inApp {
            buttons { Button("Send") { voice.finish() }.buttonStyle(.primary) }
        }
    }

    @ViewBuilder private var pictures: some View {
        if !voice.images.isEmpty { AttachmentStrip(images: voice.images, inline: true, remove: voice.removeImage) }
        if let refused = voice.refused {
            Label(refused, systemImage: "exclamationmark.triangle.fill").font(Theme.meta).foregroundStyle(Theme.failure)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var words: some View {
        let said = voice.dictation.partial
        return Text(said.isEmpty ? "Say it…" : said)
            .font(Theme.body)
            .foregroundStyle(said.isEmpty ? Theme.tertiary : Theme.text)
            // The latest words, once they are more than fit.
            .lineLimit(4).truncationMode(.head)
            .accessibilityIdentifier("agent-voice-words")
    }

    @ViewBuilder private func problem(_ problem: AgentVoice.Problem) -> some View {
        let text = problem.text(name: name, inApp: inApp)
        headline(text.title)
        if let detail = text.detail { hint(detail) }
        buttons {
            switch problem {
            case .microphoneRefused:
                Button(inApp ? "Open Settings" : "Open System Settings") { act(.openSettings) }.buttonStyle(.primary)
                Button("Type instead") { act(.openChat) }.buttonStyle(.secondary)
            case .microphone, .recognition: Button("Type instead") { act(.openChat) }.buttonStyle(.primary)
            case .away, .notSent, .kept: Button("Open chat") { act(.openChat) }.buttonStyle(.primary)
            // Here already.
            case .noHub, .off: if !inApp { Button("Open herder") { act(.openHerder) }.buttonStyle(.primary) }
            }
        }
    }

    private func headline(_ text: String) -> some View {
        Text(text).font(Theme.title).foregroundStyle(Theme.text).fixedSize(horizontal: false, vertical: true)
            .frame(minHeight: 26)
    }

    private func hint(_ text: String) -> some View {
        Text(text).font(Theme.meta).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
    }

    private func row(_ text: String, @ViewBuilder button: () -> some View) -> some View {
        HStack {
            headline(text)
            Spacer(minLength: Space.p12)
            button()
        }
    }

    private func buttons(@ViewBuilder _ content: () -> some View) -> some View {
        HStack(spacing: Space.p6, content: content).controlSize(.small).padding(.top, Space.p2)
    }
}

/// Takes images dropped on the capsule, while it `takes` them.
private struct ImageDrop: ViewModifier {
    let takes: Bool
    @Binding var targeted: Bool
    let add: ([NSItemProvider]) -> Void

    func body(content: Content) -> some View {
        content.onDrop(of: takes ? [.fileURL, .image] : [], isTargeted: $targeted) { providers in
            add(providers)
            return true
        }
    }
}

#if os(iOS)
/// The capsule over herder's page, above the tabs or the line, or over the agent's chat.
struct AgentVoiceCard: View {
    let fleet: Fleet
    let openChat: () -> Void

    var body: some View {
        let voice = AgentVoice.shared
        if voice.state != .idle, voice.fleet === fleet {
            AgentCapsule(voice: voice, name: fleet.agentName, key: nil, inApp: true) { act in
                if case .reply = act { return voice.toggle() }
                voice.dismiss()
                switch act {
                case .openChat: openChat()
                case .openSettings:
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                case .openHerder, .reply, .attach, .login: break
                }
            }
            .padding(.horizontal, Space.p12)
            .transition(.opacity)
        }
    }
}

/// The microphone at the end of the line and of the chat's header.
struct AgentTalkButton: View {
    let fleet: Fleet

    var body: some View {
        let voice = AgentVoice.shared
        // Not in the demo: what is said goes to the person's own agent.
        if voice.fleet === fleet {
            HeaderButton(symbol: voice.state == .listening ? "mic.fill" : "mic") { voice.toggle() }
                .accessibilityLabel(voice.state == .listening ? "Send what you said" : "Talk to your agent")
                .accessibilityIdentifier("agent-talk")
        }
    }
}
#endif

/// The microphone's signal while herder listens.
private struct AgentWaveform: View {
    let levels: [Float]

    var body: some View {
        HStack(spacing: 2) {
            ForEach(levels.indices, id: \.self) { index in
                Capsule().frame(width: 2, height: 2 + 14 * CGFloat(levels[index]))
            }
        }
        .foregroundStyle(Theme.accent)
        .frame(height: 18)
        .accessibilityLabel("Microphone signal")
    }
}
