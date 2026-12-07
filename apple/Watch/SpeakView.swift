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
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.black)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel", systemImage: "xmark", role: .cancel) { dismiss() }
                    }
                    ToolbarItemGroup(placement: .bottomBar) { actions }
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

    @ViewBuilder private var content: some View {
        switch step {
        case .starting:
            ProgressView()
        case .listening, .transcribing:
            VStack(spacing: 14) {
                Waveform(levels: recorder.levels, live: step == .listening)
                    .frame(height: 46)
                if step == .listening {
                    Text("Listening")
                        .font(.headline)
                        .foregroundStyle(Palette.secondary)
                } else {
                    HStack(spacing: 6) {
                        ProgressView()
                            .frame(width: 18, height: 18)
                        Text("Transcribing")
                            .font(.headline)
                            .foregroundStyle(Palette.secondary)
                    }
                }
            }
            .padding(.horizontal, 8)
        case .heard(let words):
            ScrollView {
                Text(words)
                    .font(.title3.weight(.medium))
                    .foregroundStyle(Palette.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 4)
            }
        case .failed(let reason):
            Text(reason)
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 6)
        }
    }

    /// The keyboard on the left; on the right, the one thing to do next.
    @ViewBuilder private var actions: some View {
        TextFieldLink(prompt: Text("To \(title)")) {
            Label("Keyboard", systemImage: "keyboard")
                .labelStyle(.iconOnly)
        } onSubmit: { typed in
            let typed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            if !typed.isEmpty { send(typed) }
        }
        Spacer()
        switch step {
        case .starting, .transcribing:
            EmptyView()
        case .listening:
            Button("Done", systemImage: "checkmark") { Task { await transcribe() } }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderedProminent)
                .tint(Palette.running)
        case .heard(let words):
            Button("Again", systemImage: "mic.fill") { Task { await listen() } }
                .labelStyle(.iconOnly)
            Button("Send", systemImage: "arrow.up") { send(words) }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderedProminent)
                .tint(Palette.running)
        case .failed:
            Button("Try Again", systemImage: "mic.fill") { Task { await listen() } }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderedProminent)
                .tint(Palette.running)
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

/// How loud the last moments were, as bars; still once it stops listening.
struct Waveform: View {
    let levels: [Float]
    let live: Bool

    var body: some View {
        HStack(alignment: .center, spacing: 3) {
            ForEach(Array(levels.enumerated()), id: \.offset) { _, level in
                Capsule()
                    .fill(live ? Palette.text : Palette.tertiary)
                    .frame(width: 4, height: 4 + 42 * CGFloat(level))
            }
        }
        .animation(.linear(duration: 0.07), value: levels)
    }
}

#Preview {
    SpeakView(link: PhoneLink(demo: true), title: "p22-fleet-link", step: .heard(Demo.sent)) { _ in }
}
