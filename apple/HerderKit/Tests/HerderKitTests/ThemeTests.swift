#if os(macOS)
import AppKit
@testable import HerderKit
import SwiftUI
import Testing

/// The dark theme's elevation scale: each layer is lighter than the one it sits on, none darker
/// than the canvas, and the canvas never pure black (`#161616`, a grouped page's near-black).
struct ThemeTests {
    @Test func eachDarkLayerIsLighterThanItsParent() throws {
        let scale = try [Theme.canvas, Theme.pane, Theme.card, Theme.sheet, Theme.cardInSheet].map(dark)
        #expect(scale[0] >= 0x11 / 255.0 - 0.001)
        for (parent, child) in zip(scale, scale.dropFirst()) {
            #expect(child > parent)
        }
        #expect(try dark(Theme.raised) > dark(Theme.card))
        #expect(try dark(Theme.monogram) > dark(Theme.cardInSheet))
    }

    /// One dark ramp across the apps: these values are the web's and Linux's too.
    @Test func theDarkRampHasTheSharedValues() throws {
        #expect(try hex(Theme.canvas) == 0x161616)
        #expect(try hex(Theme.pane) == 0x1C1C1C)
        #expect(try hex(Theme.card) == 0x262626)
        #expect(try hex(Theme.raised) == 0x2E2E2E)
        #expect(try hex(Theme.text) == 0xF2F2F2)
        #expect(try hex(Theme.secondary) == 0x9A9A9A)
        #expect(try hex(Theme.tertiary) == 0x808080)
        #expect(try hex(Theme.attention) == 0xFF9F0A)
        #expect(try hex(Theme.danger) == 0xFF453A)
    }

    /// Needs you is the one coloured state and failed the one red; working, done, waiting and
    /// idle are grey, as are people's and projects' monograms.
    @Test func onlyNeedsYouAndFailureAreColoured() throws {
        for neutral in [Theme.running, Theme.success, Theme.waiting, Theme.idle, Theme.monogram, Theme.onMonogram] {
            let rgb = try hex(neutral)
            #expect(rgb >> 16 == rgb & 0xFF && (rgb >> 8) & 0xFF == rgb & 0xFF)
        }
    }

    @Test func aCardTakesItsColourFromItsLayer() {
        #expect(Layer.canvas.card == Theme.card)
        #expect(Layer.pane.card == Theme.card)
        #expect(Layer.sheet.card == Theme.cardInSheet)
        #expect(Layer.pane.ground == Theme.pane)
    }

    /// The colour's `0xrrggbb` in the dark appearance.
    private func hex(_ color: Color) throws -> Int {
        var resolved: NSColor?
        try #require(NSAppearance(named: .darkAqua)).performAsCurrentDrawingAppearance {
            resolved = NSColor(color).usingColorSpace(.sRGB)
        }
        let rgb = try #require(resolved)
        return [rgb.redComponent, rgb.greenComponent, rgb.blueComponent]
            .reduce(0) { $0 << 8 | Int(($1 * 255).rounded()) }
    }

    /// The colour's luminance in the dark appearance.
    private func dark(_ color: Color) throws -> Double {
        var resolved: NSColor?
        try #require(NSAppearance(named: .darkAqua)).performAsCurrentDrawingAppearance {
            resolved = NSColor(color).usingColorSpace(.sRGB)
        }
        let rgb = try #require(resolved)
        return 0.2126 * rgb.redComponent + 0.7152 * rgb.greenComponent + 0.0722 * rgb.blueComponent
    }
}
#endif
