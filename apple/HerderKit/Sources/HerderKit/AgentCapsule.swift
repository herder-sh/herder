import Herder
import SwiftUI

/// What the person says to their agent, as they say it, and what became of it (`AgentVoice`):
/// under the Mac's menu bar, over whatever app is in front.
// screen: agent-voice
struct AgentCapsule: View {
    let voice: AgentVoice
    /// The agent's name.
    let name: String
    /// The key that talks to it, or `nil` for none.
    let key: String?
    let act: (Act) -> Void

    enum Act { case openChat, openHerder, openSettings, reply, login(Bool) }

    static let width: CGFloat = 440

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            AgentMark(name: name, size: 26)
            VStack(alignment: .leading, spacing: Space.p6) { content }
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(Space.p12)
        .frame(width: Self.width)
        .surface(radius: Radius.xl, fill: Theme.sheet, border: Theme.strokeStrong)
        .floating()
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
        if let page = voice.page {
            AgentPageLabel(page: AgentPage(name: page) { voice.dropPage() })
        }
        if let key {
            hint(voice.tapped ? "Tap \(key) to send · Esc cancels" : "Let go to send · Esc cancels")
        } else {
            hint("Esc cancels")
        }
        // With no key held, as from the line's microphone, a button ends the words too.
        if voice.tapped {
            buttons { Button("Send") { voice.finish() }.buttonStyle(.primary) }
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
        let text = problem.text(name: name)
        headline(text.title)
        if let detail = text.detail { hint(detail) }
        buttons {
            switch problem {
            case .microphoneRefused:
                Button("Open System Settings") { act(.openSettings) }.buttonStyle(.primary)
                Button("Type instead") { act(.openChat) }.buttonStyle(.secondary)
            case .microphone, .recognition: Button("Type instead") { act(.openChat) }.buttonStyle(.primary)
            case .away, .notSent: Button("Open chat") { act(.openChat) }.buttonStyle(.primary)
            case .noHub, .off: Button("Open herder") { act(.openHerder) }.buttonStyle(.primary)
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
