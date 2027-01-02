import Herder
import QuartzCore
import SwiftUI

/// A session's state as one small mark: the same set everywhere, so state reads at a glance.
/// Only needs you is coloured (the attention dot) and only a failure red; working, waiting,
/// done and idle are grey.
struct StatusGlyph: View {
    let state: SessionState
    var size: CGFloat = 10
    /// Whether working spins; the sidebar holds still, as the TUI's does.
    var pulses = true

    var body: some View {
        ZStack {
            switch state {
            case .running:
                if pulses {
                    WorkingSpinner(diameter: size + 2)
                } else {
                    Circle().trim(from: 0, to: 0.7)
                        .stroke(Theme.running, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                        .frame(width: size, height: size)
                }
            case .needsYou:
                Circle().fill(Theme.attention).frame(width: size * 0.8, height: size * 0.8)
            case .waiting:
                Image(systemName: "clock").font(.system(size: size, weight: .medium))
                    .foregroundStyle(Theme.waiting)
            case .idle:
                Circle().strokeBorder(Theme.idle, lineWidth: 1.5).frame(width: size, height: size)
            case .done:
                Image(systemName: "checkmark").font(.system(size: size, weight: .bold))
                    .foregroundStyle(Theme.success)
            case .error:
                Image(systemName: "exclamationmark.circle").font(.system(size: size + 2, weight: .semibold))
                    .foregroundStyle(Theme.failure)
            case .archived:
                Image(systemName: "archivebox").font(.system(size: size)).foregroundStyle(Theme.tertiary)
            case .moved:
                Image(systemName: "arrow.right").font(.system(size: size, weight: .semibold))
                    .foregroundStyle(Theme.tertiary)
            }
        }
        .frame(width: size * 2, height: size * 2)
        .accessibilityLabel(state.label)
    }
}

/// A machine that doesn't answer, as a dashed circle in tertiary: neutral, as nobody has to act
/// for it to come back. "Offline · 13 min ago" goes beside it.
struct OfflineGlyph: View {
    var size: CGFloat = 10

    var body: some View {
        Circle().strokeBorder(Theme.idle, style: StrokeStyle(lineWidth: 1.5, dash: [2, 2]))
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Working: a grey arc that turns. Core Animation runs it on its own. An animation of SwiftUI's
/// that repeats forever, a symbol effect too, renders the whole window again every frame, and
/// with a long transcript open that takes most of the main thread.
struct WorkingSpinner: View {
    let diameter: CGFloat

    var body: some View {
        PulseHalo(color: Theme.running, arc: true).frame(width: diameter, height: diameter)
    }
}

/// The halo of a working child's dot: a grey ring that grows from half its size and fades, over
/// and over, on Core Animation as `WorkingSpinner` turns.
struct RunningPulse: View {
    let diameter: CGFloat
    var opacity = 0.35

    var body: some View {
        PulseHalo(color: Theme.running.opacity(opacity), arc: false).frame(width: diameter, height: diameter)
    }
}

private struct PulseHalo {
    let color: Color
    /// A turning arc rather than a growing disc.
    let arc: Bool
}

#if os(iOS)
extension PulseHalo: UIViewRepresentable {
    func makeUIView(context: Context) -> PulseHaloView { PulseHaloView(arc: arc) }
    func updateUIView(_ view: PulseHaloView, context: Context) {
        view.color = color.resolve(in: context.environment).cgColor
    }
}

private final class PulseHaloView: UIView {
    private let halo = CAShapeLayer()

    private let arc: Bool

    var color: CGColor? {
        didSet {
            if arc { halo.strokeColor = color } else { halo.fillColor = color }
        }
    }

    init(arc: Bool) {
        self.arc = arc
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        layer.addSublayer(halo)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        halo.place(in: bounds, arc: arc)
    }

    // Core Animation drops a layer's animations as it leaves the window.
    override func didMoveToWindow() {
        super.didMoveToWindow()
        // A layer added by hand draws at 1x unless told the screen's scale.
        halo.contentsScale = traitCollection.displayScale
        if window != nil { arc ? halo.turn() : halo.pulse() }
    }
}
#else
extension PulseHalo: NSViewRepresentable {
    func makeNSView(context: Context) -> PulseHaloView { PulseHaloView(arc: arc) }
    func updateNSView(_ view: PulseHaloView, context: Context) {
        view.color = color.resolve(in: context.environment).cgColor
    }
}

private final class PulseHaloView: NSView {
    private let halo = CAShapeLayer()

    private let arc: Bool

    var color: CGColor? {
        didSet {
            if arc { halo.strokeColor = color } else { halo.fillColor = color }
        }
    }

    init(arc: Bool) {
        self.arc = arc
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(halo)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// Lets clicks fall through to the row the mark is in.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        halo.place(in: bounds, arc: arc)
    }

    // Core Animation drops a layer's animations as it leaves the window.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        // A layer added by hand draws at 1x unless told the screen's scale.
        halo.contentsScale = window?.backingScaleFactor ?? 2
        if window != nil { arc ? halo.turn() : halo.pulse() }
    }
}
#endif

private extension CAShapeLayer {
    func place(in bounds: CGRect, arc: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        frame = bounds
        if arc {
            // Three quarters of a circle, inset by its line so the stroke stays clear of the edge.
            let width: CGFloat = 1.5
            let path = CGMutablePath()
            path.addArc(center: CGPoint(x: bounds.midX, y: bounds.midY),
                        radius: max(0, min(bounds.width, bounds.height) / 2 - width),
                        startAngle: 0, endAngle: .pi * 1.5, clockwise: false)
            self.path = path
            fillColor = nil
            lineWidth = width
            lineCap = .round
        } else {
            path = CGPath(ellipseIn: bounds, transform: nil)
        }
        CATransaction.commit()
    }

    func turn() {
        let turn = CABasicAnimation(keyPath: "transform.rotation.z")
        turn.fromValue = 0
        turn.toValue = Double.pi * 2
        turn.duration = 1
        turn.repeatCount = .infinity
        // Else the app going to the background ends it for good.
        turn.isRemovedOnCompletion = false
        add(turn, forKey: "turn")
    }

    func pulse() {
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.5
        scale.toValue = 1
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        let pulse = CAAnimationGroup()
        pulse.animations = [scale, fade]
        pulse.duration = 1.4
        pulse.timingFunction = CAMediaTimingFunction(name: .easeOut)
        pulse.repeatCount = .infinity
        // Else the app going to the background ends it for good.
        pulse.isRemovedOnCompletion = false
        add(pulse, forKey: "pulse")
    }
}

/// A PR as a compact badge: its glyph in its state's colour, then its number in secondary
/// text, no pill; open and draft PRs add a CI mark and a warning for conflicts or requested
/// changes, as the TUI's badge does.
struct PRBadge: View {
    let pr: PullRequest

    var body: some View {
        HStack(spacing: 3) {
            Image(systemName: pr.state == .merged ? "arrow.triangle.merge" : "arrow.triangle.pull")
                .imageScale(.small)
                .foregroundStyle(pr.state.color)
            Text(verbatim: "#\(pr.number)").foregroundStyle(Theme.secondary)
            if pr.state == .open || pr.state == .draft {
                switch pr.ci {
                case .passing: Image(systemName: "checkmark").foregroundStyle(Theme.success)
                case .failing: Image(systemName: "xmark").foregroundStyle(Theme.failure)
                case .pending: Image(systemName: "circle.dotted").foregroundStyle(Theme.attention)
                case .none: EmptyView()
                }
                if pr.mergeable == .conflicting || pr.review == .changesRequested {
                    Text("!").foregroundStyle(Theme.failure)
                }
            }
        }
        .font(.caption2.weight(.semibold).monospaced())
        .lineLimit(1)
        .fixedSize()
    }
}

extension PrState {
    var color: Color {
        switch self {
        case .open: Theme.success
        case .draft: Theme.secondary
        case .merged: Theme.merged
        case .closed: Theme.failure
        }
    }
}

/// A thin usage bar: grey, amber once nearly out (90%), when the next turn may stop on it.
/// Never red: a limit is a wait, not a failure.
struct UsageBar: View {
    let percent: Double
    var height: CGFloat = 6

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.raised)
                Capsule().fill(color)
                    .frame(width: geometry.size.width * min(max(percent, 0), 100) / 100)
            }
        }
        .frame(height: height)
    }

    private var color: Color {
        percent >= 90 ? Theme.attention : Theme.secondary
    }
}
