import SwiftUI
import WatchLink

/// Reply, by voice: it listens as it opens. Done hands the recording to the iPhone, which turns
/// it into text, as the watch cannot; the words show large, to send with one tap or say again.
/// The keyboard is there for when speaking will not do.
struct SpeakView: View {
    let link: PhoneLink
    let title: String
    let send: (String) -> Void

    enum Step: Equatable {
        case starting, listening, transcribing
        case heard(String)
        case failed(String)
    }

    @State private var step: Step
    @State private var recorder: Recorder
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase

    init(link: PhoneLink, title: String, step: Step = .starting, levels: [Float]? = nil,
         send: @escaping (String) -> Void) {
        self.link = link
        self.title = title
        self.send = send
        _step = State(initialValue: step)
        _recorder = State(initialValue: levels.map { Recorder(levels: $0) } ?? Recorder())
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 4) {
                Text("To \(title)")
                    .font(.footnote)
                    .foregroundStyle(Palette.tertiary)
                    .lineLimit(1)
                ScrollView { words }
                    .scrollBounceBehavior(.basedOnSize)
                HStack(spacing: 8) {
                    pill
                    primary
                }
            }
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Color.black)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", systemImage: "xmark", role: .cancel) { dismiss() }
                }
                // For when speaking will not do.
                ToolbarItem(placement: .topBarTrailing) {
                    TextFieldLink(prompt: Text("To \(title)")) {
                        Label("Keyboard", systemImage: "keyboard")
                            .labelStyle(.iconOnly)
                    } onSubmit: { typed in
                        let typed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !typed.isEmpty { send(typed) }
                    }
                }
            }
        }
        .task {
            if step == .starting { await listen() }
        }
        // Only while it shows: closed, or the app gone to the background, it stops listening.
        .onDisappear { recorder.cancel() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .background { dismiss() }
        }
        // A minute is up: what it heard is the reply.
        .onChange(of: recorder.recording) { was, now in
            if was, !now, step == .listening { Task { await transcribe() } }
        }
    }

    /// What it heard, large; until then, what it is doing.
    @ViewBuilder private var words: some View {
        Group {
            switch step {
            case .starting, .listening:
                Text("Listening…")
                    .foregroundStyle(Palette.tertiary)
            case .transcribing:
                Text("Transcribing…")
                    .foregroundStyle(Palette.tertiary)
            case .heard(let words):
                Text(words)
                    .foregroundStyle(Palette.text)
            case .failed(let reason):
                Text(reason)
                    .foregroundStyle(Palette.secondary)
            }
        }
        .font(.title3.weight(.medium))
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The microphone's levels in a glass pill; once it has stopped listening, a tap says it again.
    private var pill: some View {
        Button {
            Task { await listen() }
        } label: {
            Group {
                if step == .listening || step == .transcribing {
                    Waveform(levels: recorder.levels, live: step == .listening)
                } else {
                    Image(systemName: "mic.fill")
                        .font(.system(size: 19, weight: .semibold))
                        .foregroundStyle(Palette.text)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(.horizontal, 12)
            .frame(height: 44)
            .contentShape(.capsule)
            .glassEffect(.regular, in: .capsule)
        }
        .buttonStyle(.plain)
        .disabled(step == .starting || step == .listening || step == .transcribing)
        .accessibilityLabel(step == .listening ? "Listening" : "Say It Again")
    }

    /// The white round button: Done while it listens, then Send.
    @ViewBuilder private var primary: some View {
        switch step {
        case .starting, .transcribing:
            ProgressView()
                .frame(width: 44, height: 44)
        case .listening:
            RoundButton(title: "Done", systemImage: "checkmark") { Task { await transcribe() } }
        case .heard(let words):
            RoundButton(title: "Send", systemImage: "arrow.up") { send(words) }
        case .failed:
            RoundButton(title: "Try Again", systemImage: "mic.fill") { Task { await listen() } }
        }
    }

    private func listen() async {
        if link.demo {
            step = .listening
            return
        }
        step = .starting
        if let problem = await recorder.start() {
            step = .failed(problem)
        } else {
            step = .listening
        }
    }

    private func transcribe() async {
        guard step == .listening else { return }
        step = .transcribing
        recorder.stop()
        switch await link.transcribe(recorder.file) {
        case .transcript(let words) where !words.isEmpty: step = .heard(words)
        case .transcript: step = .failed("Didn’t catch that.")
        case .failed(let reason): step = .failed(reason)
        default: step = .failed("Your iPhone did not answer. Open herder on it, and try again.")
        }
    }
}

/// A white round button with a black glyph: the one thing to do next.
struct RoundButton: View {
    let title: String
    let systemImage: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
                .font(.system(size: 19, weight: .bold))
                .foregroundStyle(.black)
                .frame(width: 44, height: 44)
                .background(.white, in: .circle)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
    }
}

/// How loud the last moments were, as bars; still once it stops listening.
struct Waveform: View {
    let levels: [Float]
    let live: Bool

    var body: some View {
        HStack(alignment: .center, spacing: 2.5) {
            ForEach(Array(levels.enumerated()), id: \.offset) { _, level in
                Capsule()
                    .fill(live ? Palette.text : Palette.tertiary)
                    .frame(width: 3, height: 3 + 23 * CGFloat(level))
            }
        }
        .animation(.linear(duration: 0.07), value: levels)
    }
}

#Preview {
    SpeakView(link: PhoneLink(demo: true), title: "p22-fleet-link", step: .heard(Demo.sent)) { _ in }
}
