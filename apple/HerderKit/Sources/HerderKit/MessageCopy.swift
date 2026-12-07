import SwiftUI

extension View {
    /// Copies `text`, the whole message. On a Mac a selection stops at the end of its prose, at a
    /// code block or a table. There it shows Copy and Select Text beside the message on hover, and
    /// Select Text shows the message in a text view that selects all of it; the menu of its text
    /// copies the whole message too. On a phone a long press selects a word of the message, to
    /// select any part of it, and the edit menu over it copies the whole message too.
    /// They never take a row of their own under it: the room kept for a hover put a gap between
    /// one message and the next twice the transcript's spacing. A bubble on the right has them to
    /// its left; a reply, and a message `inside` a card, over its bottom corner.
    func messageCopy(_ text: String, alignment: HorizontalAlignment = .leading, inside: Bool = false) -> some View {
        modifier(MessageCopy(text: text, alignment: alignment, inside: inside))
    }
}

private struct MessageCopy: ViewModifier {
    let text: String
    let alignment: HorizontalAlignment
    let inside: Bool
    @State private var hovering = false
    @State private var selecting = false

    func body(content: Content) -> some View {
        #if os(macOS)
        Group {
            if alignment == .trailing && !inside {
                HStack(alignment: .bottom, spacing: Space.p4) {
                    buttons.opacity(hovering ? 1 : 0)
                    content
                }
            } else {
                // On its ground, over whatever the corner holds; past the prose's reading width
                // on a wide column.
                content.overlay(alignment: .bottomTrailing) {
                    buttons.background(.ground, in: .rect(cornerRadius: Radius.sm))
                        .padding(inside ? Space.p4 : 0)
                        .opacity(hovering ? 1 : 0)
                }
            }
        }
        .onHover { hovering = $0 }
        .contextMenu {
            Button("Copy", systemImage: "doc.on.doc") { Clipboard.string = text }
            Button("Select Text", systemImage: "text.cursor") { selecting = true }
        }
        .sheet(isPresented: $selecting) { SelectTextSheet(text: text) }
        .environment(\.messageText, text)
        #else
        // A context menu here would take the long press from the selection, and lift the
        // whole message, shrunk to fit the screen.
        content.environment(\.messageText, text)
        #endif
    }

    #if os(macOS)
    private var buttons: some View {
        HStack(spacing: 0) {
            CopyButton(text: text)
            IconButton(symbol: "text.cursor", help: "Select Text") { selecting = true }
        }
        .controlSize(.small)
    }
    #endif
}

#if os(macOS)
/// A message in a text view, to select any part of it.
private struct SelectTextSheet: View {
    let text: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.p8) {
                Text("Select Text").font(Theme.heading).foregroundStyle(Theme.text)
                Spacer()
                IconButton(symbol: "doc.on.doc", help: "Copy") { Clipboard.string = text }
                IconButton(symbol: "xmark", help: "Close") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(Space.p16)
            Rectangle().fill(Theme.stroke).frame(height: 1)
            SelectableText(text: text)
        }
        .layer(.sheet)
        .frame(minWidth: 520, idealWidth: 720, minHeight: 360, idealHeight: 560)
    }
}

private struct SelectableText: NSViewRepresentable {
    let text: String

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSTextView.scrollableTextView()
        scroll.drawsBackground = false
        if let view = scroll.documentView as? NSTextView {
            view.isEditable = false
            view.font = .preferredFont(forTextStyle: .body)
            view.textColor = NSColor(Theme.text)
            view.drawsBackground = false
            view.textContainerInset = NSSize(width: 12, height: 16)
            view.setAccessibilityIdentifier("selectable-text")
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        if let view = scroll.documentView as? NSTextView, view.string != text { view.string = text }
    }
}
#endif
