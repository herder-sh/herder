"""Throwaway: puts the final #1595 test, exactly as it will be, in a tree's TranscriptScrollTests."""
import os, sys
path = sys.argv[1] + "/apple/HerderKit/Tests/HerderKitTests/TranscriptScrollTests.swift"
test = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "new-test.swift.txt")).read()
source = open(path).read()
anchor = "    @Test func aLongSessionOpensAtItsEndAndFollowsWhatComes() async throws {"
assert source.count(anchor) == 1
open(path, "w").write(source.replace(anchor, test + anchor))
