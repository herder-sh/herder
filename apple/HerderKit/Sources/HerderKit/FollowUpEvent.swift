import Herder
import SwiftUI

extension FollowUp {
    /// What happened, from the reason and the pull request: "CI failed on #345".
    var headline: String {
        switch reason {
        case .ciFailed: pr.map { "CI failed on #\($0)" } ?? "CI failed"
        case .ciPassed: pr.map { "CI passed on #\($0)" } ?? "CI passed"
        case .conflicting: pr.map { "#\($0) has merge conflicts" } ?? "The pull request has merge conflicts"
        case .changesRequested: pr.map { "Changes requested on #\($0)" } ?? "Changes requested"
        case .stalled: "Agent stopped with work unfinished"
        case .unknown: pr.map { "herder followed up on #\($0)" } ?? "herder followed up"
        }
    }

    /// What herder asked the agent to do about it.
    var request: String {
        switch reason {
        case .ciFailed: "herder asked the agent to fix it and push"
        case .ciPassed: "herder asked the agent to finish it"
        case .conflicting: "herder asked the agent to rebase"
        case .changesRequested: "herder asked the agent to address the review"
        case .stalled: "herder asked the agent to carry on"
        case .unknown: "herder sent the agent a prompt"
        }
    }

    var symbol: String {
        switch reason {
        case .ciFailed: "xmark.circle.fill"
        case .ciPassed: "checkmark.circle.fill"
        case .conflicting: "arrow.triangle.branch"
        case .changesRequested: "text.bubble"
        case .stalled: "pause.circle.fill"
        case .unknown: "arrow.triangle.pull"
        }
    }

    var tint: Color {
        switch reason {
        case .ciFailed, .conflicting, .changesRequested: Theme.failure
        case .ciPassed: Theme.success
        case .stalled: Theme.attention
        case .unknown: Theme.secondary
        }
    }
}

/// A prompt herder sent the agent on its own, as an event on the agent's side: what happened,
/// and under it what herder asked, which a click opens to the prompt itself.
struct FollowUpEvent: View {
    let id: String
    let followUp: FollowUp
    let text: String
    @Environment(\.prLinks) private var prLinks
    @Environment(\.findHighlight) private var find
    @Environment(\.transcriptExpanded) private var expanded

    var body: some View {
        let open = expanded.wrappedValue.contains(id)
        VStack(alignment: .leading, spacing: Space.p8) {
            VStack(alignment: .leading, spacing: Space.p2) {
                // The glyph carries the outcome's colour; the words stay text.
                HStack(spacing: Space.p8) {
                    Image(systemName: followUp.symbol)
                        .foregroundStyle(followUp.tint)
                        .frame(width: Space.p16)
                    Text(MarkdownText.decorated(AttributedString(followUp.headline), prs: prLinks, find: find))
                        .foregroundStyle(Theme.text)
                        .tint(Theme.link)
                }
                .font(Theme.title)
                Button {
                    if open { expanded.wrappedValue.remove(id) } else { expanded.wrappedValue.insert(id) }
                } label: {
                    HStack(spacing: Space.p4) {
                        Text(followUp.request)
                        Image(systemName: "chevron.right")
                            .font(.caption2.weight(.semibold))
                            .rotationEffect(.degrees(open ? 90 : 0))
                    }
                    .font(Theme.meta)
                    .foregroundStyle(Theme.secondary)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .help(open ? "Hide the prompt" : "Show the prompt")
                .padding(.leading, Space.p24)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel("\(followUp.headline). \(followUp.request)")
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            if open {
                QuotedPrompt(text: text)
                    .padding(.leading, Space.p24)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A prompt herder sent the agent, as sent, under the line that opens it.
struct QuotedPrompt: View {
    let text: String
    @Environment(\.prLinks) private var prLinks
    @Environment(\.findHighlight) private var find

    var body: some View {
        TranscriptText(string: MarkdownText.decorated(AttributedString(text), prs: prLinks, find: find),
                       style: .footnote, color: Theme.secondary)
            .tint(Theme.link)
            .padding(.leading, Space.p12)
            .overlay(alignment: .leading) { Rectangle().fill(Theme.stroke).frame(width: 2) }
    }
}
