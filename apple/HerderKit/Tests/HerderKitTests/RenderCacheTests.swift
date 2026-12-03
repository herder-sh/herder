import Testing
@testable import HerderKit

@MainActor
struct RenderCacheTests {
    @Test func makesAValueOnceAndKeepsIt() {
        let cache = RenderCache<String, Int>(limit: 10)
        var made = 0
        for _ in 0..<3 {
            #expect(cache.value("a") { made += 1; return 1 } == 1)
        }
        #expect(made == 1)
    }

    @Test func emptiesWhenFull() {
        let cache = RenderCache<Int, Int>(limit: 2)
        var made = 0
        for key in [1, 2, 3, 1] { _ = cache.value(key) { made += 1; return key } }
        // 3 found it full and emptied it, so 1 was made again.
        #expect(made == 4)
        _ = cache.value(3) { made += 1; return 3 }
        #expect(made == 4)
    }
}
