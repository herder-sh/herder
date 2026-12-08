import SwiftUI
import WatchLink

/// A session's latest reply, in large type; code and diffs stay on the phone. One button:
/// Reply, which listens straight away. The reply read last shows at once, while the iPhone is
/// asked for what is new.
struct ReadView: View {
    let link: PhoneLink
    let id: String
    let title: String
    @Binding var path: [Route]
    /// Reply is listening.
    @State private var speaking = Demo.speaking

    /// How tall the fade above Reply is.
    static let fade: CGFloat = 28

    var body: some View {
        Group {
            if let reply = link.replies[id] {
                ScrollView {
                    VStack(alignment: .leading, spacing: 9) {
                        if reply.text.isEmpty {
                            Text("Nothing said yet.")
                                .foregroundStyle(Palette.tertiary)
                        }
                        ForEach(Array(reply.text.components(separatedBy: "\n\n").enumerated()), id: \.offset) { _, paragraph in
                            Text(paragraph)
                        }
                    }
                    .font(.body)
                    .foregroundStyle(Palette.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 4)
                }
                // The bottom bar is no safe area: the scroll view ends above Reply, but draws its
                // text on below its frame, under the button's glass. The mask stops it at the frame
                // and fades its last line out, and the margin lets that line scroll clear of it.
                .contentMargins(.bottom, Self.fade, for: .scrollContent)
                .mask {
                    VStack(spacing: 0) {
                        Color.black
                        LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                            .frame(height: Self.fade)
                    }
                    // Up past the frame: at the top the text still scrolls under the title.
                    .padding(.top, -200)
                }
            } else if link.status == .unavailable {
                Unavailable { await link.open(id) }
            } else {
                Loading()
            }
        }
        .navigationTitle(title)
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Spacer()
                ReplyButton { speaking = true }
                Spacer()
            }
            // Asking the iPhone for what is new, over what it showed last.
            if link.refreshing, link.replies[id] != nil {
                ToolbarItem(placement: .topBarTrailing) { Refreshing() }
            }
        }
        .sheet(isPresented: $speaking) {
            SpeakView(link: link, title: title, step: Demo.speakStep, levels: Demo.speakLevels) { text in
                speaking = false
                path.append(.sent(id: id, title: title, text: text))
            }
        }
        .task(id: id) { await link.open(id) }
    }
}

/// Reply, which opens listening.
struct ReplyButton: View {
    let speak: () -> Void

    var body: some View {
        Button(action: speak) {
            Label("Reply", systemImage: "mic.fill")
                .labelStyle(.titleAndIcon)
        }
    }
}

#Preview {
    @Previewable @State var path: [Route] = []
    NavigationStack {
        ReadView(link: PhoneLink(demo: true), id: Demo.fleetLink, title: "p22-fleet-link", path: $path)
    }
}
