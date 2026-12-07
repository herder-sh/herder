import SwiftUI
import WatchLink

/// What you sent, under the end of what it answers, and that the session works on it. The watch
/// keeps no connection while it does: the answer comes as a notification. Should it come while
/// this shows, the reply opens again.
struct SentView: View {
    let link: PhoneLink
    let id: String
    let title: String
    let text: String
    @Binding var path: [Route]

    private enum Delivery: Equatable {
        case sending, sent, failed(String), unavailable
    }

    @State private var progress = Delivery.sending
    /// The reply as it was when you answered it.
    @State private var answered: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let answered, !answered.isEmpty {
                    Text(WatchProse.tail(answered))
                        .font(.footnote)
                        .foregroundStyle(Palette.tertiary)
                        .padding(.bottom, 10)
                }
                HStack {
                    Spacer(minLength: 24)
                    Text(text)
                        .font(.footnote)
                        .foregroundStyle(Palette.secondary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(
                            Palette.bubble,
                            in: UnevenRoundedRectangle(
                                topLeadingRadius: 16, bottomLeadingRadius: 16, bottomTrailingRadius: 5,
                                topTrailingRadius: 16))
                }
                .opacity(progress == .sending ? 0.6 : 1)
                .padding(.bottom, 12)
                status
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 4)
        }
        .navigationTitle(title)
        .toolbar {
            if notSent {
                ToolbarItemGroup(placement: .bottomBar) {
                    Spacer()
                    Button("Try again", systemImage: "arrow.clockwise") { Task { await send() } }
                        .labelStyle(.titleAndIcon)
                    Spacer()
                }
            }
        }
        .task {
            guard progress == .sending else { return }
            if link.replies[id] == nil { await link.open(id) }
            answered = link.replies[id]?.text
            await send()
        }
        .onChange(of: link.replies[id]) { _, reply in
            // It answered: back to the reply, which shows the answer.
            guard progress == .sent, let reply, reply.state != .running, reply.text != answered else { return }
            if case .sent? = path.last { path.removeLast() }
        }
    }

    @ViewBuilder private var status: some View {
        switch progress {
        case .sending:
            HStack(spacing: 8) {
                ProgressView()
                    .frame(width: 18, height: 18)
                Text("Sending")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
            }
        case .sent:
            WorkingLine()
            Text("You’ll feel a tap when it answers.")
                .font(.footnote)
                .foregroundStyle(Palette.tertiary)
                .padding(.top, 10)
        case .failed(let reason):
            Text(reason)
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
        case .unavailable:
            Text("Not sent: your iPhone did not answer.")
                .font(.footnote)
                .foregroundStyle(Palette.secondary)
        }
    }

    /// Whether it did not go: Try Again then takes Reply's place at the bottom.
    private var notSent: Bool {
        switch progress {
        case .failed, .unavailable: true
        case .sending, .sent: false
        }
    }

    private func send() async {
        progress = .sending
        switch await link.send(text, to: id) {
        case .ok: progress = .sent
        case .failed(let reason): progress = .failed(reason)
        default: progress = .unavailable
        }
    }
}

#Preview {
    @Previewable @State var path: [Route] = []
    NavigationStack {
        SentView(link: PhoneLink(demo: true), id: Demo.fleetLink, title: "p22-fleet-link", text: Demo.sent, path: $path)
    }
}
