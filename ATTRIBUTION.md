# Attribution

Every asset file in this repository (images, icons, fonts, sample files) has a row here.
Samples and icons defined in code need no row.

| File | Author | Source | Licence |
|---|---|---|---|
| `crates/layout/tests/pictures/red-blue-4x2.jpg` (test picture: two coloured squares) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -strip -quality 95` | CC0-1.0 |
| `crates/layout/tests/pictures/red-blue-4x2.webp` (the same picture, lossless WebP) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -define webp:lossless=true -strip` | CC0-1.0 |
| `crates/layout/tests/pictures/red-blue-4x2.gif` (the same picture, GIF) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -strip` | CC0-1.0 |
| `docs/screenshots/dashboard.csv` (made-up equipment rentals, 138 rows) | ReportCraft contributors | generated once by a short script from fixed lists and a seeded random generator (not kept); no real data | CC0-1.0 |
| `docs/screenshots/dashboard.rcr.json` (the dashboard report) | ReportCraft contributors | written for the screenshots | CC0-1.0 |
| `docs/screenshots/dashboard.png`, `report.png` (screenshots of ReportCraft's PDF output) | ReportCraft contributors | `reportcraft-cli render … --format pdf` with `CRAFT_FONTS_DIR` (Inter from storytold/craft-fonts `24784f15`, OFL-1.1), then `pdftoppm -r 90` | CC0-1.0 (the Inter glyphs: OFL-1.1) |
| `docs/screenshots/designer.png` (screenshot of ReportCraft's designer) | ReportCraft contributors | the designer's `ui.screenshot` over its control channel, filtered by `view.setFilter`; egui's bundled fonts (see below) | CC0-1.0 (the fonts: their licences in `NOTICE`) |

## Embedded by dependencies

Not files of this repository: the designer embeds them through egui's default fonts. Their notices
are in `NOTICE`.

| File | Author | Source | Licence |
|---|---|---|---|
| `Ubuntu-Light.ttf` (interface font) | Dalton Maag for Canonical Ltd. | [storytold/egui `epaint_default_fonts`](https://github.com/storytold/egui/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), upstream https://design.ubuntu.com/font | Ubuntu-font-1.0 |
| `Hack-Regular.ttf` (monospace font) | Source Foundry Authors; Bitstream (Vera), DejaVu | the same folder, upstream https://github.com/source-foundry/Hack | MIT AND Bitstream-Vera |
| `egui-icons.ttf` (five icons, a subset of emoji-icon-font) | John Slegers | the same folder, upstream https://github.com/jslegers/emoji-icon-font | MIT |
