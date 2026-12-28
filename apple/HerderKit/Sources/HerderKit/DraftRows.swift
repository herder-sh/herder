import Herder
import SwiftUI

/// The open draft's prompt as typed, for its row in the list beside it.
struct TypedPrompt: Equatable {
    var key = ""
    var text = ""
}

/// The rows of the new sessions not in a list yet: those sent and starting, those waiting for the
/// best machine, then the drafts, the newest first. Each of them that `shows`, such as those of
/// the project listed.
struct DraftRows: View {
    let fleet: Fleet
    /// The draft open; a row opens its own here.
    @Binding var draft: Draft?
    var typed = TypedPrompt()
    var drafts: PromptDrafts = .shared
    /// Whether they are rows of a `List`, as on iPhone, rather than above one.
    var listed = false
    let shows: (Draft) -> Bool

    /// A draft's row.
    struct Card: Identifiable, Equatable {
        let draft: Draft
        let text: String
        var attachments = 0
        var id: String { draft.key }
    }

    /// The drafts to list, of those `unsent` and the one `open`: every one that `shows`, where it
    /// was first written, whichever is open. The open one shows before anything is written in it,
    /// at the top, though not once it is among those `sent`, whose own rows stand for it.
    nonisolated static func cards(
        open: Draft?, typed: TypedPrompt, unsent: [PromptDrafts.Content], sent: Set<String>, shows: (Draft) -> Bool
    ) -> [Card] {
        var cards = unsent.compactMap { kept -> Card? in
            guard let draft = kept.draft, shows(draft) else { return nil }
            return Card(draft: draft, text: draft.key == typed.key && draft.key == open?.key ? typed.text : kept.text,
                        attachments: kept.images.count + kept.files.count)
        }
        if let open, shows(open), !sent.contains(open.key), !cards.contains(where: { $0.id == open.key }) {
            cards.insert(Card(draft: open, text: open.key == typed.key ? typed.text : ""), at: 0)
        }
        return cards
    }

    /// Whether there is no row to show, with no draft open.
    static func isEmpty(in fleet: Fleet, drafts: PromptDrafts = .shared, shows: (Draft) -> Bool) -> Bool {
        !fleet.starting.contains { shows($0.draft) } && !fleet.awaited(in: drafts).contains { shows($0.draft) }
            && !drafts.unsent.contains { $0.draft.map(shows) == true }
    }

    var body: some View {
        let starting = fleet.starting.filter { shows($0.draft) }
        let awaited = fleet.awaited(in: drafts).filter { shows($0.draft) }
        let cards = Self.cards(open: draft, typed: typed, unsent: drafts.unsent,
                               sent: Set(starting.map(\.draft.key) + awaited.map(\.draft.key)), shows: shows)
        ForEach(starting) { start in
            row { StartingCard(start: start, fleet: fleet) }
        }
        ForEach(awaited) { request in
            row {
                AwaitedCard(request: request, fleet: fleet, open: request.draft.key == draft?.key) {
                    open(request.draft)
                }
            }
        }
        ForEach(cards) { card in
            row {
                DraftCard(draft: card.draft, fleet: fleet, text: card.text, attachments: card.attachments,
                          open: card.id == draft?.key) {
                    open(card.draft)
                } drop: {
                    drafts.drop(card.draft)
                    if draft?.key == card.id { draft = nil }
                }
            }
        }
        if !listed, !(starting.isEmpty && awaited.isEmpty && cards.isEmpty) {
            Color.clear.frame(height: Space.p4)
        }
    }

    private func open(_ next: Draft) {
        if draft?.key != next.key { draft = next }
    }

    @ViewBuilder private func row(@ViewBuilder _ content: () -> some View) -> some View {
        if listed {
            content().taskListRow()
        } else {
            content().frame(maxWidth: 760).padding(.horizontal, Theme.paneMargin)
        }
    }
}
