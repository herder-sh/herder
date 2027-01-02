import Foundation
import Testing
@MainActor struct ZzHogTemp {
    private func block() { usleep(50_000) }
    private func keepBusy(until end: Date) async {
        while Date.now < end { block(); await Task.yield() }
    }
    @Test func hog() async {
        let end = Date.now.addingTimeInterval(240)
        let jobs = (0..<400).map { _ in Task { await keepBusy(until: end) } }
        for job in jobs { await job.value }
    }
}
