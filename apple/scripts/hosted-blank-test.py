"""Throwaway: puts the candidate regression test in a tree's TranscriptScrollTests."""
import sys
path = sys.argv[1] + "/apple/HerderKit/Tests/HerderKitTests/TranscriptScrollTests.swift"
source = open(path).read()
anchor = "    @Test func aLongSessionOpensAtItsEndAndFollowsWhatComes() async throws {"
assert source.count(anchor) == 1
test = '''    /// The composer growing a line at a time takes 16 points off the transcript's view.
    @Test(arguments: ["long", "sent", "coordinator"])
    func theEndStaysDrawnAsTheComposerGrows(_ shape: String) async throws {
        if shape == "coordinator" { loadCoordinator() } else { load() }
        let scroll = try await open()
        if shape == "sent" { for i in 0..<8 { await reply(turn: "s\\(i)", words: 5 + i * 9) } }
        var blanks: [String] = []
        for round in 0..<3 {
            for line in (Array(1...14) + [0]) {
                window.setContentSize(NSSize(width: 900, height: 700 - 16 * line))
                await Self.settle(scroll)
                await Self.spin(0.5)
                let shown = Self.texts(in: scroll).count
                if !drawn(scroll) || shown == 0 || !scroll.atEnd {
                    blanks.append("round \\(round) line \\(line): drawn=\\(drawn(scroll)) texts=\\(shown) \\(scroll.position)")
                }
            }
        }
        print("HOSTED \\(shape) blanks=\\(blanks.count) \\(blanks.prefix(6))")
        #expect(blanks.isEmpty, "\\(blanks)\\n\\(transcriptLog())")
    }

'''
open(path, "w").write(source.replace(anchor, test + anchor))
