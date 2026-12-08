import SwiftUI

/// Text with a name in it, such as "Terminal on build-runner-eu-west-1" or "Every machine on
/// hub studio": the name moves whole to the next line when it fits on one (`String.unbroken`),
/// and only when it is longer than a line breaks after a "-", "_", "@", "." or "/" in it
/// (`String.breakable`), so a name is never cut.
///
/// `lineLimit` bounds the text while its name fits a line; a name longer than a line takes the
/// lines it needs. A `truncationMode` on it reaches the text.
struct NameText: View {
    let text: String
    var font = Theme.body
    var color = Theme.text
    var alignment = TextAlignment.leading
    var lineLimit: Int?

    var body: some View {
        let frame: Alignment = alignment == .trailing ? .trailing : .leading
        ViewThatFits(in: .horizontal) {
            // Only the name's own width decides; the text wraps at its spaces in the rest.
            ZStack(alignment: frame) {
                Text(Self.name(in: text).unbroken).font(font).hidden()
                styled(text.unbroken).lineLimit(lineLimit)
                    .frame(minWidth: 0, idealWidth: 0, alignment: frame)
            }
            styled(text.breakable)
        }
    }

    /// The text's longest word, which has to fit a line to stay whole.
    static func name(in text: String) -> String {
        text.components(separatedBy: " ").max { $0.count < $1.count } ?? ""
    }

    private func styled(_ text: String) -> some View {
        Text(text).font(font).foregroundStyle(color)
            .multilineTextAlignment(alignment)
            .fixedSize(horizontal: false, vertical: true)
    }
}
