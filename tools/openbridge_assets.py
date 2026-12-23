"""Regenerates palette.rs and the icon files of crates/openbridge-egui from an unpacked
@oicl/openbridge-webcomponents npm package.

    python tools/openbridge_assets.py path/to/package

Use a version up to 2.0.0-next.155: later versions are AGPL-3.0-only, which does not fit an
MIT-licensed application. The script refuses any package that is not Apache-2.0.
"""

import json
import re
import shutil
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "crates" / "openbridge-egui"
THEMES = ["day", "dusk", "night", "bright"]

# Steps of the hue ramps for chart lines, chosen so that neighbours stay apart for colour-blind readers and all
# reach a contrast of 3:1 (the categorical tokens of OpenBridge only do so in the day palette).
SERIES = {
    "bright": "598acb 7b4000 007c57 4f468a 9c8737 935696",
    "day": "2d548b 7c4606 a28d29 9382d3 af5655 1d9da1",
    "dusk": "5d8fd5 d17370 00a6aa a28d29 bf80bf 26a07b",
    "night": "4271b3 d57b8e 9d993d 00805e 938dda a3611c",
}
STATES = ["enabled", "hover", "pressed", "focused", "disabled"]
STYLES = ["normal", "raised", "flat", "indent", "selected", "amplified", "running"]
# Rust field -> token without the leading dashes and "-color"
SINGLE = {
    "element_active": "element-active", "element_neutral": "element-neutral",
    "element_inactive": "element-inactive", "element_disabled": "element-disabled",
    "container_global": "container-global", "container_background": "container-background",
    "container_section": "container-section", "container_backdrop": "container-backdrop",
    "border_outline": "border-outline", "border_divider": "border-divider",
    "border_silhouette": "border-silhouette", "border_focus": "border-focus",
    "alarm": "alert-alarm", "warning": "alert-warning", "caution": "alert-caution", "running_fill": "alert-running",
    "on_alarm": "on-alarm-active", "on_warning": "on-warning-active", "on_caution": "on-caution-active",
    "on_running_fill": "on-running-active", "caution_outline": "alert-caution-outline",
    "warning_outline": "alert-warning-outline",
    "enhanced_secondary": "instrument-enhanced-secondary", "enhanced_tertiary": "instrument-enhanced-tertiary",
    "frame_primary": "instrument-frame-primary", "frame_secondary": "instrument-frame-secondary",
    "tick_primary": "instrument-tick-mark-primary", "tick_secondary": "instrument-tick-mark-secondary",
    "shadow_raised": "shadow-raised", "shadow_floating": "shadow-floating", "shadow_overlay": "shadow-overlay",
    "flat_activated": "flat-activated-background",
}
HUES = ["blue", "cyan", "red", "orange", "teal", "mint", "yellow", "purple", "indigo"]
SCALES = {
    "viridis": ["000", "025", "050", "075", "100"],
    "turbo": ["000", "014", "028", "042", "056", "070", "084", "100"],
    "mako": ["000", "025", "050", "075", "100"],
    "plasma": ["000", "033", "066", "100"],
}
DIVERGENT = {"hot_cold": "hot-cold", "regular": "regular"}
ICONS = """
add ai-star alerts altitude application-open arrow-down arrow-left arrow-right arrow-up auto calendar-date
caution center chart chart-contour-label chart-display-settings chart-grid chart-layers check chevron-double-left
chevron-double-right chevron-down chevron-left chevron-right chevron-up clipboard close code color compare configure
content-copy content-cut coordinate cursor-draw-icon cursor-open-hand-icon cursor-pointer-icon dashboard database
delete delta diagnostic dock-bottom dock-left dock-right drop-down duty edit error file-download file-upload filter
fire help history home id-tag image info input-keyboard layers license link link-remove list-alt-check location-label
log-add log-edit log-open manual measure media-loop media-pause media-play media-skip-next media-skip-previous
media-stop menu more more-vertical move move-item notification palette-day palette-day-bright palette-dusk
palette-night panel-left-close panel-left-open panel-right-close panel-right-open passed pending pin pipe-corner
pipe-direction pipe-end-point pipe-straight pipe-threeway plus-minus pressure print pump-on-horizontal
pump-off-horizontal rain redo refresh reset route route-export route-import route-planning running save-proposal
screen-fit screen-shot search settings simulation sort stopped sync system table tank text-icon time timer
transform-move trend trend-down trend-up twoway-analog-open undo user-settings visibility-off visibility-on
warning water waypoint-add waypoint-edit widget-add wrench sensor-water-drop limits-outside-over tide-high
""".split()


def rust_color(css: str) -> str:
    v = [float(x) for x in re.findall(r"[\d.]+(?:e-\d+)?", css)]
    if len(v) == 3:
        v.append(1.0)
    r, g, b, a = v
    if a >= 1.0:
        return f"rgb({r:.0f}, {g:.0f}, {b:.0f})"
    # Color32 is premultiplied.
    return f"rgba({r * a:.0f}, {g * a:.0f}, {b * a:.0f}, {a * 255:.0f})"


def read_themes(css: str) -> dict:
    themes = {}
    for sel, body in re.findall(r"([^{}]+)\{([^{}]*)\}", css):
        m = re.search(r'data-obc-theme="(\w+)"\]\s*$', sel.strip())
        if m:
            pairs = re.findall(r"--([\w-]+)\s*:\s*([^;]+);", body)
            themes.setdefault(m[1], {}).update({k: v.strip() for k, v in pairs})
    return themes


def main(package: Path) -> None:
    meta = json.loads((package / "package.json").read_text("utf-8"))
    if meta["license"] != "Apache-2.0":
        sys.exit(f"refusing {meta['version']}: licence is {meta['license']}, not Apache-2.0")
    themes = read_themes((package / "dist" / "openbridge.css").read_text("utf-8"))

    def color(theme: str, name: str) -> str:
        table = themes[theme]
        v = table.get(name + "-color", table.get(name))
        while v and (m := re.fullmatch(r"var\(\s*--([\w-]+)\s*\)", v)):
            v = table[m[1]]
        if v is None:
            raise KeyError(f"{theme}: {name}")
        return rust_color(v)

    out = [
        f"//! OpenBridge design tokens, generated by tools/openbridge_assets.py from version {meta['version']}.",
        "//! Do not edit.\n",
        "use egui::Color32;\n\nuse crate::theme::{Palette, States, Style};\n",
        "const fn rgb(r: u8, g: u8, b: u8) -> Color32 {\n    Color32::from_rgb(r, g, b)\n}\n",
        "const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {\n"
        "    Color32::from_rgba_premultiplied(r, g, b, a)\n}\n",
    ]
    for t in THEMES:
        out.append(f"pub static {t.upper()}: Palette = Palette {{")
        for field, token in SINGLE.items():
            out.append(f"    {field}: {color(t, token)},")
        for s in STYLES:
            bg = ", ".join(color(t, f"{s}-{st}-background") for st in STATES)
            bd = ", ".join(color(t, f"{s}-{st}-border") for st in STATES)
            on = ", ".join(color(t, f"on-{s}-{k}") for k in ("active", "neutral", "disabled"))
            out.append(f"    {s}: Style {{\n        background: States([{bg}]),\n        border: States([{bd}]),")
            out.append(f"        on: [{on}],\n    }},")
        for h in HUES:
            steps = ", ".join(color(t, f"base-{h}-{n}") for n in ("050", "100", "200", "300", "400", "500", "600"))
            out.append(f"    {h}: [{steps}],")
        out.append("    series: [" + ", ".join("rgb({}, {}, {})".format(*bytes.fromhex(h)) for h in SERIES[t].split()) + "],")
        for name, stops in SCALES.items():
            row = ", ".join(f"({int(s) / 100}, {color(t, f'data-scales-{name}-{s}')})" for s in stops)
            out.append(f"    {name}: &[{row}],")
        for name, token in DIVERGENT.items():
            row = ", ".join(
                f"({int(s) / 100}, {color(t, f'data-divergent-{token}-{s}')})" for s in ("000", "025", "049", "051", "075", "100")
            )
            out.append(f"    {name}: &[{row}],")
        out.append("};\n")
    (OUT / "src" / "palette.rs").write_text("\n".join(out), "utf-8", newline="\n")

    icons = OUT / "assets" / "icons"
    icons.mkdir(parents=True, exist_ok=True)
    src = package / "dist" / "icons"
    entries, missing = [], []
    for name in ICONS:
        stem = next((c for c in (name, f"{name}-google", f"{name}-iec") if (src / f"icon-{c}.js").exists()), None)
        if stem is None:
            missing.append(name)
            continue
        text = (src / f"icon-{stem}.js").read_text("utf-8")
        svg = re.search(r"this\.icon = svg`(.*?)`;", text, re.S)[1]
        # Drawn white and tinted at run time.
        svg = re.sub(r'(fill|stroke)="(?!none)[^"]*"', r'\1="#ffffff"', svg)
        clean = name.removesuffix("-icon").removesuffix("-proposal")
        (icons / f"{clean}.svg").write_text(svg + "\n", "utf-8", newline="\n")
        entries.append(clean)
    const = "\n".join(
        f'    {n.upper().replace("-", "_")} = "{n}",' for n in sorted(entries)
    )
    (OUT / "src" / "icon_list.rs").write_text(
        "// Generated by tools/openbridge_assets.py. Do not edit.\nicons! {\n    \"icons\", ALL:\n" + const + "\n}\n", "utf-8", newline="\n"
    )
    shutil.copy(package / "dist" / "NotoSans.ttf", OUT / "assets" / "NotoSans.ttf")
    print(f"{meta['version']}: {len(entries)} icons; missing: {missing}")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
