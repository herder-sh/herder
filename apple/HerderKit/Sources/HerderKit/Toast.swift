import SwiftUI

/// The fleet's current toast at the bottom of the window. A success is gone after a few
/// seconds; a failure stays until dismissed, and a tap shows its whole error.
struct ToastView: View {
    let fleet: Fleet
    @State private var details: Toast?

    var body: some View {
        ZStack {
            if let toast = fleet.toast {
                // Hugs its text, up to 520 pt; a longer headline is cut short.
                ViewThatFits(in: .horizontal) {
                    content(toast).fixedSize()
                    content(toast).frame(maxWidth: 520)
                }
                .surface(radius: Radius.lg, fill: Theme.card, border: Theme.strokeStrong)
                .floating()
                .contentShape(.rect(cornerRadius: Radius.lg))
                .onTapGesture { if toast.failed { details = toast } }
                #if os(iOS)
                .gesture(DragGesture(minimumDistance: 12).onEnded {
                    if $0.translation.height > 20 { dismiss(toast) }
                })
                #endif
                .padding(.horizontal, Space.p16)
                .padding(.bottom, Space.p24)
                .transition(.move(edge: .bottom).combined(with: .opacity))
                .task(id: toast.id) {
                    guard !toast.failed else { return }
                    try? await Task.sleep(for: .seconds(5))
                    dismiss(toast)
                }
            }
        }
        .animation(Motion.emphasis, value: fleet.toast)
        .sheet(item: $details) { ToastDetails(toast: $0) }
    }

    private func content(_ toast: Toast) -> some View {
        HStack(spacing: Space.p12) {
            Image(systemName: toast.failed ? Tone.danger.symbol : Tone.success.symbol)
                .foregroundStyle(toast.failed ? Theme.failure : Theme.success)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(toast.text).font(Theme.label).foregroundStyle(Theme.text)
                if let cause = toast.cause {
                    Text(cause).font(Theme.meta).foregroundStyle(Theme.secondary)
                }
            }
            .lineLimit(1)
            HStack(spacing: Space.p4) {
                if let key = toast.undo {
                    Button("Undo") { Task { await fleet.undoArchive(key) } }
                }
                #if os(macOS)
                if let file = toast.reveal {
                    Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
                }
                #endif
                if toast.failed {
                    Button("Details") { details = toast }
                }
            }
            .buttonStyle(.secondary)
            .controlSize(.small)
            if toast.failed {
                Button { dismiss(toast) } label: { Image(systemName: "xmark") }
                    .buttonStyle(IconButtonStyle())
                    .controlSize(.small)
                    .help("Dismiss")
                    .accessibilityLabel("Dismiss")
            }
        }
        .padding(.leading, Space.p16)
        .padding(.trailing, toast.failed ? Space.p8 : Space.p12)
        .padding(.vertical, Space.p8)
        .frame(minHeight: 48)
    }

    private func dismiss(_ toast: Toast) {
        if fleet.toast?.id == toast.id { fleet.toast = nil }
    }
}

extension Toast {
    /// Why a failure failed, its first cause, on the toast's second line; Details has the rest.
    var cause: String? {
        guard failed, let detail else { return nil }
        return chainLines(detail).split(separator: "\n").first.map(String.init)
    }
}

/// A failure toast's whole story: what failed as the title, then why, a cause a line,
/// selectable and wrapped, to read or copy.
struct ToastDetails: View {
    let toast: Toast
    @Environment(\.dismiss) private var dismiss

    private var message: String {
        [toast.text, toast.detail.map(chainLines)].compactMap { $0 }.joined(separator: "\n\n")
    }

    private var cause: some View {
        Text(toast.detail.map(chainLines) ?? "No more detail.")
            .font(Theme.body).foregroundStyle(Theme.secondary).textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Space.p16)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                Image(systemName: Tone.danger.symbol).foregroundStyle(Theme.failure)
                Text(toast.text).font(Theme.heading).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: Space.p8)
                CopyButton(text: message)
                Button { dismiss() } label: { Image(systemName: "xmark") }
                    .buttonStyle(IconButtonStyle())
                    .keyboardShortcut(.cancelAction)
                    .help("Close")
                    .accessibilityLabel("Close")
            }
            .padding(Space.p16)
            Rectangle().fill(Theme.stroke).frame(height: 1)
            // Scrolls only once the error outgrows the sheet.
            ViewThatFits(in: .vertical) {
                cause
                ScrollView { cause }
            }
            .frame(maxHeight: .infinity, alignment: .top)
        }
        .layer(.sheet)
        #if os(macOS)
        .frame(minWidth: 420, idealWidth: 560, minHeight: 200, idealHeight: 320)
        #else
        .presentationDetents([.medium, .large])
        #endif
    }
}
