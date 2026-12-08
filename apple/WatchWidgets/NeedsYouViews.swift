import SwiftUI
import WatchLink
import WidgetKit

/// The Smart Stack's rectangle: "2 need you", then the first two sessions with their ages.
struct NeedsYouRectangle: View {
    let snapshot: WatchSnapshot
    let date: Date

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Image("Mark")
                    .resizable()
                    .frame(width: 13, height: 13)
                    .clipShape(.circle)
                Text("herder")
            }
            .font(.caption2.weight(.semibold))
            .foregroundStyle(Palette.tertiary)
            if snapshot.needsYou == 0 {
                Text("Nothing needs you")
                    .font(.headline)
                    .foregroundStyle(Palette.text)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    Text("\(snapshot.needsYou)")
                        .font(.system(.title3, design: .rounded).weight(.bold))
                        .foregroundStyle(Palette.needsYou)
                        .widgetAccentable()
                    Text(snapshot.needsYou == 1 ? "needs you" : "need you")
                        .font(.headline)
                        .foregroundStyle(Palette.text)
                }
                ForEach(Array(snapshot.first.enumerated()), id: \.offset) { _, waiting in
                    let title = Text(waiting.title).foregroundStyle(Palette.secondary)
                    let age = Text("· \(WatchAge.text(since: waiting.updatedAt, now: date))")
                        .foregroundStyle(Palette.tertiary)
                    Text("\(title) \(age)")
                        .font(.footnote)
                        .lineLimit(1)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The complication's circle: the count, amber while something waits for you.
struct NeedsYouCircle: View {
    let snapshot: WatchSnapshot

    var body: some View {
        ZStack {
            AccessoryWidgetBackground()
            VStack(spacing: -2) {
                Text("\(snapshot.needsYou)")
                    .font(.system(.title2, design: .rounded).weight(.bold))
                    .foregroundStyle(snapshot.needsYou > 0 ? Palette.needsYou : Palette.text)
                    .widgetAccentable()
                Text("herder")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(Palette.tertiary)
            }
        }
        .accessibilityLabel(snapshot.needsYou == 1 ? "1 session needs you" : "\(snapshot.needsYou) sessions need you")
    }
}
