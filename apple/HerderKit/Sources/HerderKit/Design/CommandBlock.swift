import SwiftUI

/// A command for the user to run in a terminal, on as many lines as it has, selectable, with
/// its copy button: what to install or run on a machine.
///
/// Do: a command to paste as is. Don't: output, logs or code to read (those are a transcript's
/// code block), or an id (a `KeyValueRow` with `copyable`).
struct CommandBlock: View {
    let command: String

    var body: some View {
        HStack(alignment: .top, spacing: Space.p8) {
            Text(command)
                .font(Theme.mono)
                .foregroundStyle(Theme.text)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, Space.p12)
            CopyButton(text: command)
                .controlSize(.small)
                .padding(.top, Space.p8)
        }
        .padding(.leading, Space.p12)
        .padding(.trailing, Space.p4)
        .surface(radius: Radius.md, fill: Theme.raised)
    }
}
