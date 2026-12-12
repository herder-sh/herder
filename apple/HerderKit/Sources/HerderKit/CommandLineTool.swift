#if os(macOS)
import AppKit
import Foundation
import SwiftUI

/// The `herder` command in Terminal for the direct-download Mac app, the way VS Code installs
/// `code`: /usr/local/bin/herder, a symlink to the binary the app bundles, so it follows the
/// app's updates and runs against the same ~/ data and config as the app's daemon.
enum CommandLineTool {
    static let link = "/usr/local/bin/herder"

    enum State: Equatable {
        /// Links to this app's binary.
        case installed
        /// Nothing there, or a link into a herder.app that moved or is gone.
        case missing
        /// Another install owns it, as Homebrew or `herder update`; left alone.
        case other
    }

    static var state: State {
        let files = FileManager.default
        // Does not follow the link, so a dangling one still counts.
        guard (try? files.attributesOfItem(atPath: link)) != nil else { return .missing }
        guard let target = try? files.destinationOfSymbolicLink(atPath: link) else { return .other }
        if target == ThisMacAgent.binary.path { return .installed }
        return target.contains(".app/") ? .missing : .other
    }

    /// Links /usr/local/bin/herder to this app's binary behind macOS's admin prompt. Returns
    /// what to tell the person, or nil when they cancelled the prompt.
    @MainActor static func install() -> String? {
        switch state {
        case .installed: return done
        case .other: return "\(link) is another herder install, so herder left it. Remove it to use this app’s."
        case .missing: break
        }
        let target = ThisMacAgent.binary.path
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
        let source = """
            do shell script "mkdir -p /usr/local/bin && ln -sfn " & quoted form of "\(target)" & " \(link)" \
            with administrator privileges
            """
        var error: NSDictionary?
        _ = NSAppleScript(source: source)?.executeAndReturnError(&error)
        if let error {
            // -128: the person cancelled the password prompt.
            if error[NSAppleScript.errorNumber] as? Int == -128 { return nil }
            return error[NSAppleScript.errorMessage] as? String ?? "herder couldn’t install the command."
        }
        return state == .installed ? done : "herder couldn’t install the command."
    }

    static let done = "Type herder in Terminal."
}

/// herder › Install Command-Line Tool…: installs the command, or fixes a link to a moved app,
/// and says how it went.
@MainActor public func installCommandLineTool() {
    guard ThisMacAgent.bundled, let message = CommandLineTool.install() else { return }
    let alert = NSAlert()
    alert.messageText = CommandLineTool.state == .installed ? "The herder command is installed" : "herder command not installed"
    alert.informativeText = message
    alert.runModal()
}

/// Welcome's quiet offer, once this Mac is set up: one tap installs the command.
struct InstallCommandLineToolButton: View {
    @State private var state = CommandLineTool.state
    @State private var message: String?

    var body: some View {
        if state != .installed || message != nil {
            HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                if state != .installed {
                    Button("Install the herder command for Terminal") {
                        message = CommandLineTool.install()
                        state = CommandLineTool.state
                    }
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .accessibilityIdentifier("install-command-line-tool")
                }
                if let message {
                    Text(message).font(Theme.body).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}
#endif
