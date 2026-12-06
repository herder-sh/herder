import SwiftUI
import WatchLink

/// Where a session stands, as a dot: amber waiting for you, blue working, grey otherwise.
struct StateDot: View {
    let state: WatchSession.State

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .background {
                if state != .idle { Circle().fill(color.opacity(0.2)).frame(width: 14, height: 14) }
            }
            .frame(width: 14, height: 14)
    }

    private var color: Color {
        switch state {
        case .needsYou: Palette.needsYou
        case .running: Palette.running
        case .idle: Palette.tertiary
        }
    }
}

/// "Working", with a pulse while motion is welcome.
struct WorkingLine: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pulsing = false

    var body: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(Palette.running)
                .frame(width: 8, height: 8)
                .background {
                    Circle()
                        .fill(Palette.running.opacity(0.32))
                        .scaleEffect(pulsing ? 2.4 : 0.6)
                        .opacity(pulsing ? 0 : 1)
                }
            Text("Working")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Palette.runningText)
        }
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.easeOut(duration: 1.6).repeatForever(autoreverses: false)) { pulsing = true }
        }
    }
}

/// The one thing the watch says when the iPhone does not answer.
struct Unavailable: View {
    let retry: () async -> Void

    var body: some View {
        VStack(spacing: 12) {
            Text("Open herder on your iPhone")
                .font(.body)
                .foregroundStyle(Palette.secondary)
                .multilineTextAlignment(.center)
            Button("Try again") { Task { await retry() } }
        }
        .padding(.horizontal, 6)
    }
}
