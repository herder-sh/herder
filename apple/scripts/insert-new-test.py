"""Throwaway: puts the shapes that may go blank in a tree's TranscriptScrollTests, told by BLANK_CASES."""
import sys
path = sys.argv[1] + "/apple/HerderKit/Tests/HerderKitTests/TranscriptScrollTests.swift"
source = open(path).read()
anchor = "    @Test func aLongSessionOpensAtItsEndAndFollowsWhatComes() async throws {"
assert source.count(anchor) == 1
test = '''    /// Throwaway: "<width> <shape>", one process's cases in the order given.
    @Test(arguments: (ProcessInfo.processInfo.environment["BLANK_CASES"] ?? "").split(separator: ",").map(String.init))
    func blankShapes(_ shape: String) async throws {
        let width = Double(shape.split(separator: " ")[0]) ?? 566
        func size(_ line: Int) { window.setContentSize(NSSize(width: width, height: 584 - 16 * Double(line))) }
        var line = 0
        size(line)
        load()
        let scroll = try await open()
        func item(_ id: String, _ turn: String, _ body: ItemBody) -> Event {
            script.event(.itemAdded(item: Item(agentMessage: nil, parentCallId: nil, id: id, turnId: turn, body: body)))
        }
        func add(_ events: [Event]) async {
            fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
            await Self.spin(0.1)
        }
        var steps: [String] = []
        func check(_ when: String) {
            let shown = drawn(scroll) && !Self.texts(in: scroll).isEmpty
            steps.append("\\(when)\\(shown ? "" : "=BLANK"):\\(Int(scroll.height))/\\(Int(scroll.fromEnd))")
        }
        check("open")
        if !shape.contains("plain") {
            let live = shape.contains("live")
            for i in 0..<4 { await reply(turn: live ? "s\\(i)" : "s\\(5 + i * 9)", words: 5 + i * 9) }
            check("replies")
            for turn in 0..<3 {
                let id = (live ? "live" : "n") + "\\(turn)"
                await add([script.event(.turnStarted(turnId: id)), item("u", id, .userMessage(text: "Next step.", attachments: []))])
                for round in 0..<7 {
                    if shape.contains("typing") {
                        line = (line + 1) % 12
                        size(line)
                    }
                    await add([item("m\\(round)", id, .assistantMessage(text: "Round \\(round): the retry worker reads `max_attempts` from the queue config, so the cap holds for **every** handler.\\n\\n- `src/jobs/retry.rs` backs off exponentially, with jitter\\n- `src/webhooks/stripe.rs` acknowledges before it persists\\n\\n```rust\\nlet delay = base * 2u32.pow(attempt.min(8)) + jitter();\\n```"))])
                    await add([item("c\\(round)", id, .toolCall(name: "Bash", input: "{}")),
                               item("r\\(round)", id, .toolResult(callId: "c\\(round)", output: "ok", isError: false))])
                    if shape.contains("typing") { check("t\\(turn).\\(round)") }
                }
                await add([script.event(.turnCompleted(turnId: id, usage: nil))])
                await Self.settle(scroll)
                check("turn\\(turn)")
            }
        }
        for round in 0..<2 {
            for line in Array(1...11) + [0] {
                size(line)
                await Self.spin(0.6)
                check("r\\(round).\\(line)")
            }
        }
        print("SHAPE \\(shape) blanks=\\(steps.filter { $0.contains("BLANK") }.count) \\(steps.joined(separator: " "))")
        print("LOGOF \\(shape)\\n\\(transcriptLog())")
    }

'''
assert source.count("lines.suffix(80)") == 1
source = source.replace("lines.suffix(80)", "lines.suffix(4000)")
open(path, "w").write(source.replace(anchor, test + anchor))
