import Foundation
import SwiftUI

/// A share over the last minutes as a bare line, as Activity Monitor draws CPU history: a
/// 1.25 pt stroke with round caps and joins, no fill, axes, dots or box, on a fixed 0–100
/// scale so noise never looks like a spike. Time runs left to right, the newest point at the
/// trailing edge and `span` seconds across; a gap longer than `gap` breaks the line. Size it
/// with `frame`; `tint` is `Theme.secondary`, or `Theme.attention` for a share that is a
/// warning now.
struct Sparkline: View {
    /// Each point's time and share (0 to 100), oldest first.
    let points: [(at: Date, value: Double)]
    var span: TimeInterval = WorkloadHistory.width
    var gap: TimeInterval = WorkloadHistory.gap
    var tint: Color = Theme.secondary

    var body: some View {
        SparklineShape(points: points, span: span, gap: gap)
            .stroke(tint, style: StrokeStyle(lineWidth: 1.25, lineCap: .round, lineJoin: .round))
            .accessibilityHidden(true)
    }
}

private struct SparklineShape: Shape {
    let points: [(at: Date, value: Double)]
    let span: TimeInterval
    let gap: TimeInterval

    func path(in rect: CGRect) -> Path {
        var path = Path()
        guard let newest = points.last?.at, span > 0 else { return path }
        // Inset by half the stroke, so a line at 0 or 100% is drawn whole.
        let box = rect.insetBy(dx: 0.625, dy: 0.625)
        var previous: Date?
        for point in points {
            let x = box.maxX - CGFloat(newest.timeIntervalSince(point.at) / span) * box.width
            let y = box.maxY - CGFloat(min(max(point.value, 0), 100) / 100) * box.height
            let spot = CGPoint(x: max(x, box.minX), y: y)
            if let previous, point.at.timeIntervalSince(previous) <= gap {
                path.addLine(to: spot)
            } else {
                path.move(to: spot)
            }
            previous = point.at
        }
        return path
    }
}
