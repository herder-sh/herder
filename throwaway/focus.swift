
#if os(iOS)
extension ScreenshotTests {
    /// Throwaway: whether a tapped field in Add MCP server keeps the keyboard for 20 seconds.
    func testKeyboardStays() throws {
        guard try launch() else { return finish() }
        guard hubSection("Providers") else { return finish() }
        let add = app.buttons["Add MCP server"].firstMatch
        for _ in 0..<6 where !add.exists {
            app.swipeUp(velocity: .slow)
            Thread.sleep(forTimeInterval: 0.5)
        }
        var rounds: [String] = []
        for round in 1...5 {
            guard wait(add, "Add MCP server") else { break }
            reveal(add)
            let name = app.descendants(matching: .any)["mcp-name"].firstMatch
            press(add, opening: name)
            guard wait(name, "mcp-name") else { break }
            Thread.sleep(forTimeInterval: 1)
            press(name)
            let start = Date()
            var had = false, seen = "", samples = 0
            while Date().timeIntervalSince(start) < 20 {
                let has = name.exists && (name.value(forKey: "hasKeyboardFocus") as? Bool) == true
                samples += 1
                if has != had {
                    seen += String(format: " %@@%.1fs", has ? "got" : "LOST", Date().timeIntervalSince(start))
                    had = has
                }
                Thread.sleep(forTimeInterval: 0.2)
            }
            rounds.append("round \(round):\(seen.isEmpty ? " NEVER" : seen) (\(samples) looks)")
            let cancel = app.buttons["Cancel"].firstMatch
            if cancel.exists { press(cancel) } else { dismiss() }
            settle()
        }
        let note = XCTAttachment(string: rounds.joined(separator: "\n"))
        note.name = "focus"
        note.lifetime = .keepAlways
        self.add(note)
        let bad = rounds.filter { $0.contains("LOST") || $0.contains("NEVER") }
        if !bad.isEmpty { XCTFail("FOCUS " + rounds.joined(separator: " | ")) }
        finish()
    }
}
#endif
