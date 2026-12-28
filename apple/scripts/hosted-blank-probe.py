"""Throwaway: puts the candidate regression test in a tree's TranscriptScrollTests."""
import sys
path = sys.argv[1] + "/apple/HerderKit/Tests/HerderKitTests/TranscriptScrollTests.swift"
source = open(path).read()
anchor = "    @Test func aLongSessionOpensAtItsEndAndFollowsWhatComes() async throws {"
assert source.count(anchor) == 1
test = '''    /// Throwaway probe: which shape goes blank on the lazy list as the view gets shorter.
    @Test(arguments: ["566 plain", "566 live", "566 live up", "566 sends", "900 live", "430 live"])
    func probeBlankAsTheViewShrinks(_ shape: String) async throws {
        let width = Double(shape.split(separator: " ")[0]) ?? 566
        func size(_ line: Int) { window.setContentSize(NSSize(width: width, height: 584 - 16 * Double(line))) }
        size(0)
        load()
        let scroll = try await open()
        func item(_ id: String, _ turn: String, _ body: ItemBody) -> Event {
            script.event(.itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: turn, body: body)))
        }
        func add(_ events: [Event]) async {
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
            await Self.spin(0.1)
        }
        if shape.contains("sends") || shape.contains("live") {
            for i in 0..<4 { await reply(turn: "s\\(i)", words: 5 + i * 9) }
        }
        if shape.contains("live") {
            for turn in 0..<3 {
                let id = "live\\(turn)"
                await add([script.event(.turnStarted(turnId: id)), item("u", id, .userMessage(text: "Next step.", attachments: []))])
                for round in 0..<7 {
                    await add([item("m\\(round)", id, .assistantMessage(text: "Round \\(round): the retry worker reads `max_attempts` from the queue config, so the cap holds for **every** handler.\\n\\n- `src/jobs/retry.rs` backs off exponentially, with jitter\\n- `src/webhooks/stripe.rs` acknowledges before it persists\\n\\n```rust\\nlet delay = base * 2u32.pow(attempt.min(8)) + jitter();\\n```"))])
                    await add([item("c\\(round)", id, .toolCall(name: "Bash", input: "{}")),
                               item("r\\(round)", id, .toolResult(callId: "c\\(round)", output: "ok", isError: false))])
                }
                await add([script.event(.turnCompleted(turnId: id, usage: nil))])
                await Self.settle(scroll)
            }
        }
        if shape.hasSuffix("up") {
            await Self.wheel(scroll, 1500)
            await Self.wheel(scroll, -Int(scroll.fromEnd) - 100)
        }
        var blanks: [String] = []
        for round in 0..<2 {
            for line in Array(1...11) + [0] {
                size(line)
                await Self.spin(0.6)
                if !drawn(scroll) || Self.texts(in: scroll).isEmpty { blanks.append("r\\(round) l\\(line) \\(scroll.position)") }
            }
        }
        let log = transcriptLog()
        print("HOSTED \\(shape) blanks=\\(blanks.count) logged=\\(log.components(separatedBy: "\\nblank").count - 1 + log.components(separatedBy: " blank session").count - 1) \\(blanks.prefix(6))")
        print("LOGOF \\(shape)\\n\\(log)")
        #expect(blanks.isEmpty)
    }

'''
open(path, "w").write(source.replace(anchor, test + anchor))
