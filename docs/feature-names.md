# Feature names

The names ReportCraft shows to people, checked against storytold/craft-contrib
`standards/naming.md`. Command ids, report-file values (`"kind": "slicer"`) and code keep their
names; only labels, help and docs for readers change. This is a naming record, not legal advice.

| Shown as | Was | Decision | Why |
| --- | --- | --- | --- |
| Export XLSX…, Export XLSX (data only)… | Export Excel… | Renamed, 2026-12-11 | Excel is a Microsoft product name; the label names the file format instead (rule 3: formats we support stay accurate, as `Open PSD`). |
| Export DOCX… | Export Word… | Renamed, 2026-12-11 | Word is a Microsoft product name; the label names the format. |
| Filter control (Insert menu, properties panel) | Slicer | Renamed, 2026-12-11 | "Slicer" is the name Microsoft (Excel, Power BI) and Google (Sheets) give this feature, and no register search was done: unclear means no (rule 5). "Filter control" says what it is in ordinary words: a list, drop-down or range that sets a filter. |
| Import QWeb template… (hover: a report template from Odoo, in XML) | Import Odoo QWeb template… | Renamed, 2026-12-11 | QWeb is the template format we read; Odoo, the product, is named in the hover text only, as a factual compatibility statement (rule 3). |
| Semicolon (spreadsheets in French, German…) | Semicolon (Excel in French, German…) | Renamed, 2026-12-11 | A product name in a label. |
| Excel serial (a date number format) | | Kept | The name of an interchange format the user's data is in (rule 3): dates written as a spreadsheet day count. |
| Cross-tab | | Kept | A common descriptive name: crosstab or cross-tab is the name for this table in several unrelated reporting products and in statistics. |
| KPI tile | | Kept | Ordinary words: a key performance indicator shown on a tile. |
| ReportCraft | | Kept | The app's own name, after the Craft apps' pattern. |

Not done for the names kept: the register searches of rule 4 (USPTO, EUIPO, WIPO). A Craft owner
may ask for them when ReportCraft is proposed to the suite.
