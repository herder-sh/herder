import SwiftUI
import WatchLink

/// The sessions waiting for you, then the ones working, then the rest; the Crown scrolls them.
/// The list shown last shows at once, while the iPhone is asked for what is new.
struct SessionsView: View {
    let link: PhoneLink

    var body: some View {
        Group {
            if link.sessions.isEmpty {
                switch link.status {
                case .loading: Loading()
                case .unavailable: Unavailable { await link.open() }
                case .ready:
                    Text("No sessions")
                        .foregroundStyle(Palette.tertiary)
                }
            } else {
                List(link.sessions) { session in
                    NavigationLink(value: Route.read(id: session.id, title: session.title)) {
                        SessionRow(session: session)
                    }
                }
            }
        }
        .navigationTitle("Sessions")
        .toolbar {
            // Asking the iPhone for what is new, over the list it showed last.
            if link.refreshing, !link.sessions.isEmpty {
                ToolbarItem(placement: .topBarTrailing) { Refreshing() }
            }
        }
        // Each time the list shows, the first time and back from a session.
        .onAppear { Task { await link.open() } }
    }
}

/// A session: its state, title and age, then its question or the last thing it said.
struct SessionRow: View {
    let session: WatchSession

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 5) {
                StateDot(state: session.state)
                Text(session.title)
                    .font(.headline)
                    .foregroundStyle(Palette.text)
                    .lineLimit(1)
                Spacer(minLength: 4)
                TimelineView(.everyMinute) { context in
                    Text(WatchAge.text(since: session.updatedAt, now: context.date))
                        .font(.footnote.weight(.medium))
                        .monospacedDigit()
                        .foregroundStyle(Palette.tertiary)
                }
            }
            if session.state == .running {
                Text("Working…")
                    .font(.subheadline)
                    .foregroundStyle(Palette.runningText)
            } else if !session.line.isEmpty {
                Text(session.line)
                    .font(.subheadline)
                    .foregroundStyle(Palette.line)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
    }
}

#Preview {
    NavigationStack { SessionsView(link: PhoneLink(demo: true)) }
}
