import Foundation
@testable import HerderKit
import Testing

/// How long something has run: a turn or agent left running for weeks counts days, not
/// thousands of hours or minutes ("1 143h 32m", "68 611:54" before).
struct ElapsedTests {
    @Test func longRunsCountDays() {
        let weeks: TimeInterval = 47 * 86_400 + 15 * 3_600 + 32 * 60
        let days = Duration.seconds(47 * 86_400).formatted(.units(allowed: [.days], width: .narrow))
        #expect(Elapsed.text(weeks).hasPrefix(days))
        #expect(Elapsed.clock(weeks) == Elapsed.text(weeks))
        // Short runs read as before: a clock under an hour, then hours and minutes.
        #expect(Elapsed.clock(247) == Duration.seconds(247).formatted(.time(pattern: .minuteSecond)))
        #expect(Elapsed.text(3_840) == Duration.seconds(3_840).formatted(.units(allowed: [.hours, .minutes], width: .narrow)))
    }
}
