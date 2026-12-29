import OSLog
import SwiftUI

/// The transcript's scroll geometry in whole points: what the transcript log tells, and what
/// it compares to tell only changes.
struct TranscriptScrollState: Equatable {
    var contentHeight: CGFloat
    var offsetY: CGFloat
    var visible: CGRect
    var container: CGSize
    var insetTop: CGFloat
    var insetBottom: CGFloat

    /// Where the view's rect lies against the content.
    enum Placement: String {
        /// Within the scroll range.
        case inside
        /// Scrolled past the content's top.
        case aboveTop
        /// Scrolled past the content's end.
        case pastEnd
        /// Showing none of the content: what a blank transcript would look like.
        case outside
    }

    init(contentHeight: CGFloat, offsetY: CGFloat, visible: CGRect, container: CGSize,
         insetTop: CGFloat = 0, insetBottom: CGFloat = 0) {
        self.contentHeight = contentHeight.rounded()
        self.offsetY = offsetY.rounded()
        self.visible = CGRect(x: visible.minX.rounded(), y: visible.minY.rounded(),
                              width: visible.width.rounded(), height: visible.height.rounded())
        self.container = CGSize(width: container.width.rounded(), height: container.height.rounded())
        self.insetTop = insetTop.rounded()
        self.insetBottom = insetBottom.rounded()
    }

    init(_ geometry: ScrollGeometry) {
        self.init(contentHeight: geometry.contentSize.height, offsetY: geometry.contentOffset.y,
                  visible: geometry.visibleRect, container: geometry.containerSize,
                  insetTop: geometry.contentInsets.top, insetBottom: geometry.contentInsets.bottom)
    }

    /// The offset that shows the content's end at the view's bottom, or its top when the
    /// content is shorter than the view.
    var endOffset: CGFloat { max(contentHeight + insetBottom - container.height, -insetTop) }

    /// The view's bottom is above the content's end, by any whole point.
    var shortOfEnd: Bool { offsetY < endOffset - 0.5 }

    /// The view lies past the content's end: blank, or showing only its last few points.
    var pastEnd: Bool { offsetY > endOffset + 1 }

    var placement: Placement {
        if contentHeight > 0 && (visible.minY >= contentHeight || visible.maxY <= 0) { return .outside }
        if offsetY < -insetTop - 1 { return .aboveTop }
        if pastEnd { return .pastEnd }
        return .inside
    }

    /// No block in view though the transcript has some: the blank transcript.
    static func blank(visible: Int, blocks: Int) -> Bool { visible == 0 && blocks > 0 }

    /// Whether the content came out shorter than in `old` and left the view past its end:
    /// rows were measured smaller, or a turn folded, and the
    /// scroll view kept its offset, so the transcript shows blank with its scroller still long.
    /// A bounce at the end goes past it too, but on content that did not shrink.
    func shrankFromUnder(_ old: Self) -> Bool {
        contentHeight < old.contentHeight && [.pastEnd, .outside].contains(placement)
    }

    /// The content fits in the view, insets and all: there is nowhere to scroll.
    var fits: Bool { contentHeight + insetTop + insetBottom <= container.height + 1 }

    /// Whether the view's bottom is within `slack` of the content's end, or past it; always,
    /// for content that fits, which the scroll view lays at the bottom, wherever its insets put
    /// that.
    func atEnd(within slack: CGFloat) -> Bool {
        fits || visible.maxY >= contentHeight + insetBottom - slack
    }

    /// Whether a move with no drag, on the iPhone, is a tap on the status bar: the view moves as
    /// nothing resizes. Not one back to where the end was a moment ago, one of `ends`: a jump to
    /// the end that landed after another block had come. On a busy phone that was over half a
    /// second later, and taken as the reader leaving, it stopped following a session that streams.
    func scrollsToTop(from old: Self, ends: [CGFloat]) -> Bool {
        endOffset == old.endOffset && !ends.contains { abs($0 - offsetY) <= Self.endSlack }
    }

    /// What the transcript does as its geometry goes from `old` to this, for a reader who
    /// `follows` its end: whether they follow it now, and where the view goes.
    ///
    /// A view past the content's end goes back to it, exactly, whatever put it there: content
    /// that shrank from under it, the composer growing a line, or a jump to the end that landed
    /// before its rows were measured. (A bounce past the end is the reader's hand, which
    /// the view leaves alone while it scrolls: this is not asked then.)
    ///
    /// A reader who follows the end stops only by moving up, away from it: the view goes up
    /// and its distance to the end grows. Their scroll's phase says so first, but on the Mac a
    /// wheel's phase can end before the view moves, and the move often comes with a resize, as
    /// the rows scrolled into view are measured or a round arrives; taken as a resize, it took
    /// them back to the end. Anything else that leaves them short of the end takes them back
    /// to it: a resize (a block more, rows measured again, the composer or the queue tray
    /// changing the view's height), or a jump to the end that landed short, before its rows
    /// were measured, or before the block just sent was laid out. Taken as the reader leaving, that
    /// landing let go of the end on a send or the arrow, and the next block was left out of view.
    ///
    /// A reader who doesn't follow the end follows it again once they are at it.
    func follow(from old: Self, follows: Bool, readerScrolled: Bool = false) -> Follow {
        // Nowhere to scroll: a session of a few lines, or the composer just let go of its
        // keyboard. Nothing moves the view, which would take the keyboard as it comes.
        if fits { return Follow(follows: true, move: .none) }
        if pastEnd { return Follow(follows: true, move: .clamp) }
        // At the end within the slack: a reader who follows it goes to it exactly. A jump to the
        // end row lands a point short of it.
        if atEnd(within: Self.endSlack) {
            return Follow(follows: true, move: follows && shortOfEnd ? .exact : .none)
        }
        guard follows else { return Follow(follows: false, move: .none) }
        let up = offsetY < old.offsetY - Self.endSlack
        let away = endOffset - offsetY > old.endOffset - old.offsetY + Self.endSlack
        if readerScrolled && up && away {
            return Follow(follows: false, move: .none)
        }
        return Follow(follows: true, move: .toEnd)
    }

    /// Whether the reader follows the end, and where the view goes.
    struct Follow: Equatable {
        var follows: Bool
        var move: Move
    }

    enum Move: Equatable {
        /// It stays.
        case none
        /// To the end row, after the last block.
        case toEnd
        /// From within a point or two of the end to `endOffset`, exactly.
        case exact
        /// Back to `endOffset`, from past it.
        case clamp
    }

    /// How near the end the view is at it: the scroll view's own rounding. Any nearer the
    /// top is the reader leaving it, however little: with a slack as wide as a line, a reader
    /// dragging up a session that streams was taken back down by each block that came.
    static let endSlack: CGFloat = 2
}

/// Where a transcript's end was in the last few seconds: where a jump to it can still land, on
/// a busy phone, after another block has come.
struct TranscriptEnds {
    private var ends: [(offset: CGFloat, at: ContinuousClock.Instant)] = []

    /// The end is at `offset`, or a jump to it goes there. The one before was the end until now,
    /// however long ago it was added: nothing tells of a view that rests there.
    mutating func add(_ offset: CGFloat, at now: ContinuousClock.Instant = .now) {
        if !ends.isEmpty { ends[ends.count - 1].at = now }
        ends.removeAll { $0.offset == offset || now - $0.at > Self.kept }
        ends.append((offset, now))
    }

    func recent(at now: ContinuousClock.Instant = .now) -> [CGFloat] {
        ends.filter { now - $0.at <= Self.kept }.map(\.offset)
    }

    /// Longer than a late jump was seen to take after the next block, half a second to one; no
    /// longer, as a tap on the status bar can pass where an end was.
    private static let kept = Duration.seconds(5)
}


/// Logs the transcript's scroll state, to find out why a long transcript goes blank. Numbers
/// and block ids only: a transcript's text is its owner's. A plain box, not observed: logging
/// redraws nothing. Lines that only tell the view moved come at most twice a second; a blank,
/// the view leaving its content, the end reached or left and blocks added come at once.
@MainActor final class TranscriptLog {
    private static let logger = Logger(subsystem: "sh.herder.Herder", category: "transcript")
    /// The least time between two lines that only tell the view moved.
    private static let interval: Duration = .milliseconds(500)

    private var state: TranscriptScrollState?
    private var placement = TranscriptScrollState.Placement.inside
    private var toldGeometry: ContinuousClock.Instant?
    private var toldVisible: ContinuousClock.Instant?
    private var first: String?
    private var last: String?
    /// How many blocks were in view; `nil` until the view first says.
    private var count: Int?
    private var blocks = 0
    private var atEnd = true
    /// When the transcript last went blank, while it is.
    private var blankSince: ContinuousClock.Instant?
    /// Whether this view told Sentry of a shrink already.
    private var reported = false

    func appeared(_ key: SessionKey, blocks: Int) {
        self.blocks = blocks
        Self.logger.notice("appear \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
    }

    func geometry(_ state: TranscriptScrollState, blocks: Int, key: SessionKey) {
        self.state = state
        self.blocks = blocks
        let placement = state.placement
        let moved = placement != self.placement
        self.placement = placement
        let now = ContinuousClock.now
        if moved && placement != .inside {
            Self.logger.error("outside-content \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        } else if moved || Self.due(toldGeometry, now) {
            Self.logger.notice("geometry \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        } else {
            return
        }
        toldGeometry = now
    }

    /// The ids of the blocks in view, top first.
    func visible(_ ids: [String], blocks: Int, key: SessionKey) {
        self.blocks = blocks
        let wasBlank = count.map { TranscriptScrollState.blank(visible: $0, blocks: blocks) } ?? false
        (first, last, count) = (ids.first, ids.last, ids.count)
        let blank = TranscriptScrollState.blank(visible: ids.count, blocks: blocks)
        let now = ContinuousClock.now
        if blank && !wasBlank {
            blankSince = now
            Self.logger.error("blank \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        } else if wasBlank && !blank {
            let ms = blankSince.map { Self.milliseconds(now - $0) } ?? "-"
            blankSince = nil
            Self.logger.notice("drawn after=\(ms, privacy: .public)ms \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        } else if Self.due(toldVisible, now) {
            Self.logger.notice("visible \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        } else {
            return
        }
        toldVisible = now
    }

    /// The view lay past the content's end, blank, before it went back to the end: what the
    /// owner's transcript did after a send, kept as a signal it comes back. `shrank` when the
    /// content shrank from under it, which also goes to Sentry, once a session view, while the
    /// person shares diagnostics: the kind alone, no numbers or ids.
    func pastEnd(_ state: TranscriptScrollState, shrank: Bool, blocks: Int, key: SessionKey) {
        self.state = state
        self.blocks = blocks
        let line = shrank ? "shrank" : "past-end"
        Self.logger.error("\(line, privacy: .public) \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
        guard shrank, !reported else { return }
        reported = true
        AppSentry.report(Self.shrankKind)
    }

    /// The issue Sentry gets for a transcript that shrank from under its view.
    static let shrankKind = "TranscriptShrankFromUnder"

    func blocks(from old: Int, to new: Int, key: SessionKey) {
        blocks = new
        Self.logger.notice("blocks \(old, privacy: .public)->\(new, privacy: .public) \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
    }

    /// The rows the reader read moved from under them, and the view went after them: by `drift`
    /// points down, or to where they were laid out again, `nil`.
    func kept(drift: CGFloat?, key: SessionKey) {
        let by = drift.map { Self.points($0) } ?? "relaid"
        Self.logger.notice("kept-place by=\(by, privacy: .public) \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
    }

    /// The scroll view's phase: the reader's hand, or a scroll of the app's own.
    func phase(_ phase: String, key: SessionKey) {
        Self.logger.notice("phase=\(phase, privacy: .public) \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
    }

    func atEnd(_ atEnd: Bool, blocks: Int, key: SessionKey) {
        self.atEnd = atEnd
        self.blocks = blocks
        Self.logger.notice("at-end=\(atEnd, privacy: .public) \(Self.name(key), privacy: .public) \(self.summary, privacy: .public)")
    }

    private static func due(_ told: ContinuousClock.Instant?, _ now: ContinuousClock.Instant) -> Bool {
        told.map { now - $0 >= interval } ?? true
    }

    private static func name(_ key: SessionKey) -> String { "session=\(key.hostId)/\(key.sessionId)" }

    private static func milliseconds(_ duration: Duration) -> String {
        String(format: "%.0f", Double(duration.components.seconds) * 1000 + Double(duration.components.attoseconds) / 1e15)
    }

    /// The last geometry and the blocks in view, on one line.
    private var summary: String {
        var line = "at-end=\(atEnd) blocks=\(blocks) visible=\(count.map(String.init) ?? "-")"
        line += " first=\(first ?? "-") last=\(last ?? "-")"
        if let state {
            let v = state.visible
            line += " content=\(Self.points(state.contentHeight)) offset=\(Self.points(state.offsetY))"
            line += " rect=\(Self.points(v.minX)),\(Self.points(v.minY)),\(Self.points(v.width))x\(Self.points(v.height))"
            line += " container=\(Self.points(state.container.width))x\(Self.points(state.container.height))"
            line += " insets=\(Self.points(state.insetTop)),\(Self.points(state.insetBottom))"
            line += " placement=\(state.placement.rawValue)"
        }
        return line
    }

    private static func points(_ value: CGFloat) -> String { String(format: "%.0f", Double(value)) }
}
