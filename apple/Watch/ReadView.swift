import SwiftUI
import WatchLink

/// A session's latest reply, in large type; code and diffs stay on the phone. One button:
/// Reply, which listens straight away.
struct ReadView: View {
    let link: PhoneLink
    let id: String
    let title: String
    @Binding var path: [Route]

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
            } else if link.status == .unavailable {
                Unavailable { await link.open(id) }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(title)
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Spacer()
                ReplyButton(title: title) { text in
                    path.append(.sent(id: id, title: title, text: text))
                }
                Spacer()
            }
        }
        .task(id: id) { await link.open(id) }
    }
}

/// Reply: the watch's own text input, dictation first, with whom it goes to as its prompt.
struct ReplyButton: View {
    let title: String
    let send: (String) -> Void

    var body: some View {
        TextFieldLink(prompt: Text("To \(title)")) {
            Label("Reply", systemImage: "mic.fill")
                .labelStyle(.titleAndIcon)
        } onSubmit: { text in
            let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { send(text) }
        }
    }
}

#Preview {
    @Previewable @State var path: [Route] = []
    NavigationStack {
        ReadView(link: PhoneLink(demo: true), id: Demo.fleetLink, title: "p22-fleet-link", path: $path)
    }
}
