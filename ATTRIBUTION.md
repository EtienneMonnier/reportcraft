# Attribution

Every asset file in this repository (images, icons, fonts, sample files) has a row here.
Samples and icons defined in code need no row.

| File | Author | Source | Licence |
|---|---|---|---|
| `crates/layout/tests/pictures/red-blue-4x2.jpg` (test picture: two coloured squares) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -strip -quality 95` | CC0-1.0 |
| `crates/layout/tests/pictures/red-blue-4x2.webp` (the same picture, lossless WebP) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -define webp:lossless=true -strip` | CC0-1.0 |
| `crates/layout/tests/pictures/red-blue-4x2.gif` (the same picture, GIF) | ReportCraft contributors | made with ImageMagick: `magick -size 2x2 xc:red -size 2x2 xc:blue +append -strip` | CC0-1.0 |
| `assets/app-icon/reportcraft.svg` (app icon: a report page with a heading and a bar chart) | ReportCraft contributors | original work, hand-written SVG; no other product's icon used or traced | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/scalable/apps/io.github.etiennemonnier.reportcraft.svg` | ReportCraft contributors | copy of `assets/app-icon/reportcraft.svg` (`packaging/icons.sh`) | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/16x16/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/24x24/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/32x32/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/48x48/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/64x64/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/128x128/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/256x256/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/512x512/apps/io.github.etiennemonnier.reportcraft.png` | ReportCraft contributors | rendered from `assets/app-icon/reportcraft.svg` by `packaging/icons.sh` | MIT OR Apache-2.0 |

## Adapted code

Ported from another project under a licence on the suite's list; each file keeps the upstream
notice in its header comment and says what changed.

| File | Upstream | Commit | Licence |
|---|---|---|---|
| `packaging/env.sh`, `packaging/icons.sh`, `packaging/linux/package.sh`, `packaging/linux/nfpm.yaml`, `packaging/linux/postinst.sh`, `packaging/linux/flatpak-bundle.sh`, `packaging/linux/flatpak/io.github.etiennemonnier.reportcraft.bundle.yml` (the CUPS client module unchanged), and the shape of `packaging/linux/io.github.etiennemonnier.reportcraft.metainfo.xml.in` | [storytold/gridcraft `packaging/`](https://github.com/storytold/gridcraft/tree/03dafaa5efd2a06a7d987f394dcdf5b35adc4fe1/packaging), Copyright (c) 2026 ArtCraft Team and the GridCraft contributors | `03dafaa5efd2a06a7d987f394dcdf5b35adc4fe1` | MIT OR Apache-2.0 |

The Flatpak bundle downloads and builds the CUPS client tools (`lp`, `lpstat`, `lpoptions`) from
[OpenPrinting CUPS 2.4.20](https://github.com/OpenPrinting/cups/releases/tag/v2.4.20) at packaging
time (Apache-2.0, with CUPS' exception for linking with GPL-2.0 and LGPL-2.0 software); no CUPS
file is in this repository, and the bundle installs its `LICENSE` and `NOTICE`.

## Embedded by dependencies

Not files of this repository: the designer embeds them through egui's default fonts. Their notices
are in `NOTICE`.

| File | Author | Source | Licence |
|---|---|---|---|
| `Ubuntu-Light.ttf` (interface font) | Dalton Maag for Canonical Ltd. | [storytold/egui `epaint_default_fonts`](https://github.com/storytold/egui/tree/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts), upstream https://design.ubuntu.com/font | Ubuntu-font-1.0 |
| `Hack-Regular.ttf` (monospace font) | Source Foundry Authors; Bitstream (Vera), DejaVu | the same folder, upstream https://github.com/source-foundry/Hack | MIT AND Bitstream-Vera |
| `egui-icons.ttf` (five icons, a subset of emoji-icon-font) | John Slegers | the same folder, upstream https://github.com/jslegers/emoji-icon-font | MIT |
