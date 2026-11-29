import CoreGraphics
@testable import HerderKit
import Testing

struct TranscriptLogTests {
    /// A 600 pt view on 5,000 pt of transcript, at `offset`.
    private func state(offset: CGFloat, content: CGFloat = 5000, height: CGFloat = 600) -> TranscriptScrollState {
        TranscriptScrollState(contentHeight: content, offsetY: offset,
                              visible: CGRect(x: 0, y: offset, width: 800, height: height),
                              container: CGSize(width: 800, height: height))
    }

    @Test func aViewWithinTheContentIsInside() {
        #expect(state(offset: 0).placement == .inside)
        #expect(state(offset: 2000).placement == .inside)
        #expect(state(offset: 4400).placement == .inside)
        // Rounding in the scroll view's own arithmetic is not overscroll.
        #expect(state(offset: 4400.6).placement == .inside)
    }

    @Test func scrolledPastEitherEdgeIsSaid() {
        #expect(state(offset: -40).placement == .aboveTop)
        #expect(state(offset: 4500).placement == .pastEnd)
    }

    @Test func aViewShowingNoneOfTheContentIsOutside() {
        #expect(state(offset: 5000).placement == .outside)
        #expect(state(offset: 9000).placement == .outside)
        #expect(state(offset: -600).placement == .outside)
        // The content shrank under a view that stayed where it was.
        #expect(state(offset: 4400, content: 1200).placement == .outside)
    }

    @Test func insetsWidenTheRange() {
        let state = TranscriptScrollState(contentHeight: 5000, offsetY: 4420,
                                          visible: CGRect(x: 0, y: 4420, width: 800, height: 600),
                                          container: CGSize(width: 800, height: 600), insetTop: 0, insetBottom: 20)
        #expect(state.placement == .inside)
    }

    @Test func aContentShorterThanTheViewRestsAtItsTop() {
        #expect(state(offset: 0, content: 300).placement == .inside)
        #expect(state(offset: 10, content: 300).placement == .pastEnd)
    }

    /// What the owner's Mac logged as its transcript went blank: the content shrank by a
    /// thousand points while the offset stayed, past the new end. Its window was taller than
    /// 623 points, which is what puts 1675 past the end of 2298 points of content.
    @Test func contentShrinkingFromUnderTheViewIsCaught() {
        let before = state(offset: 1675, content: 3446, height: 900)
        #expect(state(offset: 1675, content: 2298, height: 900).shrankFromUnder(before))
        #expect(state(offset: 4400, content: 1200).shrankFromUnder(state(offset: 4400)))
    }

    @Test func aBounceOrAShrinkThatLeavesTheViewInsideIsLeftAlone() {
        // A bounce at the end, on content that did not shrink.
        #expect(!state(offset: 4500).shrankFromUnder(state(offset: 4400)))
        // Content that shrank above a view still within it.
        #expect(!state(offset: 1000, content: 4000).shrankFromUnder(state(offset: 1000)))
        // Content that grew.
        #expect(!state(offset: 4400, content: 6000).shrankFromUnder(state(offset: 4400)))
    }

    /// The owner's send: rows measured smaller after the view went to the end left it past the
    /// new end, blank. Back to the end, whether or not the reader followed it.
    @Test func aShrinkThatLeavesTheViewPastTheEndGoesBackToIt() {
        let before = state(offset: 1675, content: 3446, height: 900)
        let after = state(offset: 1675, content: 2298, height: 900)
        #expect(after.follow(from: before, follows: true) == .init(follows: true, move: .clamp))
        #expect(after.follow(from: before, follows: false) == .init(follows: true, move: .clamp))
    }

    /// A block more, or the composer collapsing, that the scroll view's anchor did not follow:
    /// a reader at the end goes on following it, one reading above is left alone.
    @Test func aResizeTakesAReaderWhoFollowsBackToTheEnd() {
        let atEnd = state(offset: 4400)
        let grown = state(offset: 4400, content: 5600)
        #expect(grown.follow(from: atEnd, follows: true) == .init(follows: true, move: .toEnd))
        #expect(grown.follow(from: atEnd, follows: false) == .init(follows: false, move: .none))
        let taller = TranscriptScrollState(contentHeight: 5000, offsetY: 4400,
                                           visible: CGRect(x: 0, y: 4400, width: 800, height: 500),
                                           container: CGSize(width: 800, height: 500))
        #expect(taller.follow(from: atEnd, follows: true) == .init(follows: true, move: .toEnd))
        // Kept at the end by the anchor: nothing to do.
        #expect(state(offset: 5000, content: 5600).follow(from: atEnd, follows: true) == .init(follows: true, move: .none))
    }

    /// Only the reader moves the view on a layout that kept its size: they follow the end if
    /// they left the view there, and growth no longer takes them anywhere.
    @Test func theReaderAloneDecidesWhetherTheyFollow() {
        #expect(state(offset: 2000).follow(from: state(offset: 4400), follows: true) == .init(follows: false, move: .none))
        #expect(state(offset: 4400).follow(from: state(offset: 2000), follows: false) == .init(follows: true, move: .none))
        // A few points up is up: the next block would otherwise take them back down.
        #expect(state(offset: 4380).follow(from: state(offset: 4400), follows: true) == .init(follows: false, move: .none))
    }

    /// The composer grew a line and the view ended up past the end, on content and a view that
    /// then kept their size: back to the end, exactly, though nothing resized.
    @Test func aViewPastTheEndGoesBackToItWithoutAResize() {
        let past = TranscriptScrollState(contentHeight: 21449, offsetY: 21448,
                                         visible: CGRect(x: 0, y: 21448, width: 566, height: 314),
                                         container: CGSize(width: 566, height: 314))
        #expect(past.follow(from: past, follows: true) == .init(follows: true, move: .clamp))
        #expect(past.endOffset == 21135)
        #expect(state(offset: 4400).endOffset == 4400)
        #expect(state(offset: 0, content: 300).endOffset == 0)
    }

    /// A session of a few lines on the iPhone: its content laid at the bottom of a view with
    /// insets, short of nothing. It is at its end, and nothing moves it, though the keyboard
    /// comes and the view shrinks.
    @Test func contentThatFitsIsAtItsEndAndStays() {
        let fits = TranscriptScrollState(contentHeight: 300, offsetY: -260,
                                         visible: CGRect(x: 0, y: -260, width: 390, height: 600),
                                         container: CGSize(width: 390, height: 600), insetTop: 100, insetBottom: 34)
        #expect(fits.atEnd(within: TranscriptScrollState.endSlack))
        let keyboard = TranscriptScrollState(contentHeight: 300, offsetY: -60,
                                             visible: CGRect(x: 0, y: -60, width: 390, height: 434),
                                             container: CGSize(width: 390, height: 434), insetTop: 100, insetBottom: 34)
        #expect(keyboard.follow(from: fits, follows: true) == .init(follows: true, move: .none))
        #expect(keyboard.follow(from: fits, follows: false) == .init(follows: true, move: .none))
    }

    @Test func noBlockInViewOfATranscriptWithBlocksIsBlank() {
        #expect(TranscriptScrollState.blank(visible: 0, blocks: 120))
        #expect(!TranscriptScrollState.blank(visible: 3, blocks: 120))
        #expect(!TranscriptScrollState.blank(visible: 0, blocks: 0))
    }
}
