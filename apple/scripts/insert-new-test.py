"""Throwaway: puts the final #1595 test in a tree, with a line that tells what each step showed."""
import os, sys
path = sys.argv[1] + "/apple/HerderKit/Tests/HerderKitTests/TranscriptScrollTests.swift"
test = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "new-test.swift.txt")).read()
mark = "            #expect(drawn(scroll) && !Self.texts"
assert test.count(mark) == 1
test = test.replace(mark, '            print("STEP \\(lines) drawn=\\(drawn(scroll)) texts=\\(Self.texts(in: scroll).count) fromEnd=\\(scroll.fromEnd) height=\\(scroll.height)")\n' + mark)
source = open(path).read()
anchor = "    @Test func aLongSessionOpensAtItsEndAndFollowsWhatComes() async throws {"
assert source.count(anchor) == 1
open(path, "w").write(source.replace(anchor, test + anchor))
