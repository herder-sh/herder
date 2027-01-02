import SwiftUI

/// A message inline in a page or sheet, in the flow of its content, on a plain group with its
/// tone only in its glyph: `.info` for context the
/// user should know, `.warning` for something to look at, `.danger` for what is broken or
/// cannot be undone, `.success` for a result. Its tone's icon leads, a bold title states the
/// fact, an optional line says more, and `actions` carry the fix: every warning and danger
/// callout that the user can act on has its fix beside it.
///
/// Do: one callout per concern, above what it concerns. Don't: stack callouts, use one for
/// help text (use an `InfoButton`), or a danger callout for something that is merely off.
struct Callout<Actions: View>: View {
    let tone: Tone
    let title: String
    var message = ""
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(alignment: .top, spacing: Space.p12) {
            Group {
                // Something to look at is the needs-you dot, as on every list; a glyph otherwise.
                if tone == .warning {
                    Circle().fill(Theme.attention).frame(width: 8, height: 8)
                } else {
                    Image(systemName: tone.symbol).font(.body).foregroundStyle(tone.foreground)
                }
            }
            .frame(minWidth: 18, minHeight: 18)
            VStack(alignment: .leading, spacing: Space.p4) {
                Text(title).font(Theme.label).foregroundStyle(Theme.text)
                    .fixedSize(horizontal: false, vertical: true)
                if !message.isEmpty {
                    Text(LocalizedStringKey(message)).font(Theme.body).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if Actions.self != EmptyView.self {
                    HStack(spacing: Space.p8) { actions }
                        .controlSize(.small)
                        .padding(.top, Space.p4)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(Space.p12)
        .surface(radius: Radius.lg)
        .accessibilityElement(children: .combine)
    }
}

extension Callout where Actions == EmptyView {
    init(_ tone: Tone, title: String, message: String = "") {
        self.init(tone: tone, title: title, message: message) { EmptyView() }
    }
}

/// What a list, table or page shows with nothing in it: an icon, a title saying what would be
/// here, one sentence on how it gets here, and the one action that adds the first. It is where
/// a page explains what it is for.
///
/// Do: "No accounts yet" + "Add a Claude or Codex login to run sessions." + Add account. Don't:
/// an illustration, a joke, or more than one button.
struct EmptyState<Action: View>: View {
    let symbol: String
    let title: String
    var message = ""
    @ViewBuilder var action: Action

    var body: some View {
        VStack(spacing: Space.p12) {
            Image(systemName: symbol)
                .font(.system(size: 20, weight: .regular))
                .foregroundStyle(Theme.secondary)
                .frame(width: 44, height: 44)
                .background(Theme.raised, in: .rect(cornerRadius: Radius.lg))
            VStack(spacing: Space.p4) {
                Text(title).font(Theme.heading).foregroundStyle(Theme.text)
                if !message.isEmpty {
                    Text(LocalizedStringKey(message)).font(Theme.body).foregroundStyle(Theme.secondary)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: 360)
                }
            }
            if Action.self != EmptyView.self {
                action.padding(.top, Space.p4)
            }
        }
        .padding(.vertical, Space.p40)
        .padding(.horizontal, Space.p24)
        .frame(maxWidth: .infinity)
    }
}

extension EmptyState where Action == EmptyView {
    init(symbol: String, title: String, message: String = "") {
        self.init(symbol: symbol, title: title, message: message) { EmptyView() }
    }
}
