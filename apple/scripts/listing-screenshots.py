#!/usr/bin/env python3
"""Frames the iOS app's App Store screenshots: each shot apple/listing/listing.toml names,
under its caption, on herder.sh's dark background, at the 6.9" iPhone's 1320×2868 and, from the
iPad's shots (`ipad-` where the iPhone's are `ios-`), at the 13" iPad's 2064×2752.

usage: apple/scripts/listing-screenshots.py <shots> <out>
  <shots>  the ScreenshotTests PNGs, such as the `screenshots` workflow's artifact
           (scripts/site-screenshots.sh shows how to fetch it)
  <out>    where the frames go, as 01-ios-home.png, 01-ipad-home.png and so on, for
           app-store-listing.py

Needs ImageMagick's magick.
"""
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# herder.sh's Tokyo Night: its background, text and accent.
BG, FG, ACCENT, LINE = "#1a1b26", "#c0caf5", "#7aa2f7", "#2f334d"
INTER = ROOT / "site/fonts/inter.woff2"
MONO = ROOT / "site/fonts/jetbrains-mono.woff2"
# Each device's frame: its size, then the shot, scaled to `shot` wide with rounded corners, at
# `top` below the caption, and the brand's and the caption's point size and offset.
DEVICES = {
    "ios": {"size": (1320, 2868), "shot": 1040, "top": 500, "corner": 72, "brand": (44, 130), "caption": (84, 220)},
    "ipad": {"size": (2064, 2752), "shot": 1560, "top": 560, "corner": 40, "brand": (56, 150), "caption": (104, 250)},
}


def frame(device: dict, shot: Path, caption: str, out: Path) -> None:
    (width, full), shot_width, top, radius = device["size"], device["shot"], device["top"], device["corner"]
    # The screen's own proportions, which the frame's are.
    height = round(shot_width * full / width)
    (brand, brand_top), (size, caption_top) = device["brand"], device["caption"]
    subprocess.run(
        [
            "magick",
            "-size", f"{width}x{full}", f"gradient:{BG}-#16161e",
            # The brand, as the site's header writes it, then the caption.
            "-font", str(MONO), "-fill", ACCENT, "-pointsize", str(brand),
            "-gravity", "north", "-annotate", f"+0+{brand_top}", "herder",
            "-font", str(INTER), "-fill", FG, "-stroke", FG, "-strokewidth", "2", "-pointsize", str(size),
            "-size", f"{width - 160}x", "-background", "none",
            f"caption:{caption}", "-gravity", "north", "-geometry", f"+0+{caption_top}", "-composite",
            "-stroke", "none",
            # A hairline border, then the shot over it with its corners rounded.
            "(", "-size", f"{shot_width + 6}x{height + 6}", "xc:none", "-fill", LINE,
            "-draw", f"roundrectangle 0,0 {shot_width + 5},{height + 5} {radius + 3},{radius + 3}", ")",
            "-geometry", f"+0+{top - 3}", "-composite",
            "(", str(shot), "-resize", f"{shot_width}x{height}!", "-alpha", "set",
            "(", "+clone", "-alpha", "transparent", "-fill", "white",
            "-draw", f"roundrectangle 0,0 {shot_width - 1},{height - 1} {radius},{radius}", ")",
            "-compose", "DstIn", "-composite", "-compose", "Over", ")",
            "-geometry", f"+0+{top}", "-composite",
            # App Store Connect refuses screenshots with an alpha channel.
            "-alpha", "off", "-depth", "8", str(out),
        ],
        check=True,
    )


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    shots, out = Path(sys.argv[1]), Path(sys.argv[2])
    listing = tomllib.loads((ROOT / "apple/listing/listing.toml").read_text())
    out.mkdir(parents=True, exist_ok=True)
    missing = []
    for index, entry in enumerate(listing["screenshots"], 1):
        for name, device in DEVICES.items():
            # The listing names the iPhone's shot; the iPad's is named the same after its prefix.
            name = entry["shot"].replace("ios-", f"{name}-", 1)
            shot = shots / f"{name}.png"
            if not shot.exists():
                missing.append(name)
                continue
            target = out / f"{index:02}-{name}.png"
            frame(device, shot, entry["caption"], target)
            print(target.name)
    if missing:
        sys.exit(f"missing: {', '.join(missing)}")


if __name__ == "__main__":
    main()
