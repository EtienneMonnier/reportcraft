# Roadmap

> **Last updated:** 2026-12-05

Items have an id (`R<milestone>.<n>`), an owner (**maintainers** or **open**) and pending changes
(`- [ ]`). Each item points to the requirement it serves in [specification.md](specification.md)
(§ numbers) and has a GitHub issue titled `… (R<id>)`. Claim a pending change before starting
it: `— claimed: <name>, branch <branch>`.
Anything marked **decision** waits for a maintainer.

## R0 — Foundation (done)
- [x] R0.1 Workspace, lints, never-crash rules, layering check (`cargo xtask ci`)
- [x] R0.2 Versioned report model (bands, groups, sort, parameters, aggregates)
- [x] R0.3 `DataSource` seam with in-memory and CSV sources
- [x] R0.4 Banded layout: page breaks, group headers/footers, totals, page numbers; HTML writer
- [x] R0.5 Engine commands, CLI (`commands`, `render`, `run`, `sample`, `mcp`), MCP server

## R1 — Data connections (owner: open)
- [x] R1.1 SQLite source (read-only), with a query and typed columns (#1)
  - [x] Pick the database file through a named connection (R1.3: `"saved": NAME`)
  - [x] Restrict MCP agents to saved connections (specification §11; see R1.3)
- [x] R1.2 PostgreSQL source (read-only role, statement timeout, row cap) — first target: Odoo databases (#2)
  - [x] TLS connections (`sslmode` disable / prefer / require / verify-full) through rustls — decided 2026-11-11: pure Rust
  - [ ] Client certificates (`sslcert`, `sslkey`) and a CA file of the connection's own (`sslrootcert`; today the system's, or `SSL_CERT_FILE`)
  - [ ] Read `~/.pgpass` / `PGPASSFILE` as libpq does (PGPASSWORD works today)
  - [ ] Run the live PostgreSQL tests in CI (needs a PostgreSQL service in craft-common-actions or a local job)
- [x] R1.3 Named connections stored through craft-settings; secrets in the OS keychain, never in reports (#3)
  - [x] Let an MCP session use saved connections only (no raw file path or connection string), as §11 asks
  - [x] Saved connections in report files by name (`"data": {"connection": "odoo-prod", "query": …}`), so a report knows where its data lives
    - [ ] Edit the subreport dataset queries in the designer (today in the file or with `report.setData`)
    - [ ] Keep load options with the report's data (time limit, cache time)
  - [ ] A connections panel in the designer (R3), with a password field that never shows the kept one
- [ ] R1.4 ODBC source (SQL Server and legacy databases such as Advantage) — decided 2026-11-11: pure Rust for now, so SQL Server through a Rust driver (tiberius) and no ODBC yet; ODBC (Advantage, others) waits, as it needs the system's driver manager and the vendor's C driver (#4)
  - [x] SQL Server source in pure Rust (tiberius): read-only query, schema discovery and previews, saved connections, CLI `--sqlserver`, designer
  - [ ] ODBC for Advantage and other databases with no Rust driver (waits on the pure-Rust decision)
  - [ ] Windows (integrated) and Microsoft Entra logins (SQL Server logins only today)
  - [ ] Named instances (`Server=host\INSTANCE`, found through the SQL Server Browser) and a CA file of the connection's own
  - [ ] Run the live SQL Server tests in CI (needs a SQL Server service in craft-common-actions or a local job)
- [x] R1.5 Report parameters passed to queries as bound parameters (never string-spliced) (#5)
- [x] R1.6 Query log (what ran, when, how many rows) (#6)
  - [ ] Show the log in the designer's data panel (R3)
  - [ ] Keep the log across runs (a file next to the settings) once named connections land (R1.3)
- [x] R1.7 Schema discovery: tables, views, columns, types, keys and relationships, with data preview (§2 FR-DATA-002) (#26)
  - [x] PostgreSQL schema discovery with R1.2 (same `SchemaSource` trait)
- [x] R1.8 Typed parameters: number, boolean, date, date range, single and multiple choice, with defaults, allowed values, validation and dependent parameters (§7) (#27)
  - [ ] Dependent parameters: choices computed from a query that uses other parameters (e.g. items of the chosen branch)
- [x] R1.9 Cancel long-running queries and renders; time and memory limits (§10, §13) (#28)
  - [ ] CLI: Ctrl+C sends PostgreSQL a cancel before exiting (today the server stops the statement at its time limit)
  - [ ] Designer: a Stop button and progress while a query or render runs (R3)
  - [ ] MCP: progress notifications for long commands
  - [ ] CPU limit (one core per render today; revisit with a server profile)
- [x] R1.10 Optional cache of query results, with the refresh time shown (§2 FR-DATA-004, §5) (#29)
  - [ ] Keep the cache across runs (on disk, next to the settings) once named connections land (R1.3)
  - [ ] Warn about stale data in the designer and dashboards (§5), with a per-report refresh policy

## R2 — Paginated reports (owner: open)
- [x] R2.1 Number, date and currency formats on fields (shared rules with GridCraft's numfmt where possible) (#7)
  - [x] Day and month names in the report's language (`%A`, `%B`, `%a`, `%b`, `%p`)
  - [x] Boolean format (`Yes`/`No`, `Oui`/`Non`) and a text format (upper case, prefix/suffix) (#7)
    - [ ] Typed booleans in XLSX under a yes/no format (today the words, as the report shows them)
  - [ ] Dates stored as numbers (Unix time, Excel serials) read by the date format
- [x] R2.2 Formula fields (expression language: arithmetic, text, dates, `if`) — decided: Excel-style formulas (`IF`, `SUM`, `ROUND`…, fields as `[table.field]`), the syntax most report users already know; no embedded scripting language (a shared report must not run code) (#8)
  - [x] `TEXT(value, format)` and numbers turned into text in the report's locale (`10,8` in French)
  - [x] Running totals: `RUNNINGSUM([field])` and `RUNNINGCOUNT([field])` over the rows a band summarises, up to the current row (#8)
    - [x] Running totals over an outer group or the whole report: a second argument, the field they start again at or `"report"` (#8)
    - [x] Page totals in page footers: they total the detail rows of their page (#8)
      - [ ] Rows of subreports in the page's totals (an invoice's lines read through a subreport), and a detail row whose subreport runs over pages counted on the page it starts on (today the one it ends on)
      - [ ] Page totals in page headers (needs the page laid out first: a second pass)
  - [x] Totals in named formulas (a computed field that reads its group's sum): over the row's innermost group, or the report without groups (#8)
    - [ ] Totals over an outer group or the whole report in a grouped report (a function of its own: SUM takes several ranges)
    - [ ] Running totals in named formulas (they need the layout's order)
  - [x] Formulas on element properties: visibility and page breaks (R2.10), colour and background (R2.4)
  - [x] `PAGENUMBER()` / `TOTALPAGES()` in formulas: the report laid out again with the first layout's page counts when `TOTALPAGES()` is shown (#8)
    - [ ] Page numbers in subreports (today `#N/A`: a subreport is laid out on a page of its own, then cut)
  - [ ] A formula editor in the designer with the function list, field names and live errors (R3)
- [x] R2.3 Keep-together, repeat group header on new page, page break before group (#9)
  - [x] Keep a band with the next one (a group header never alone at the bottom of a page): `keep_with_next` on group headers
  - [x] `keep_with_next` on other bands: a detail row with the footers closing after it (and the report footer), a subreport's report header with its first band (#9)
    - [ ] The main report's header kept with the first group (today it always starts page one, so it can't move; a "keep with next" there would need a blank first page)
    - [ ] Turn it on in imported QWeb templates where Odoo's tables keep their header row with the first line
  - [x] Widow/orphan control for detail rows (at least N rows of a group on a page): `min_rows` on groups (#9)
    - [ ] Widow/orphan control for a report without groups, and for a subreport's rows
    - [ ] Measure kept rows that grow (`can_grow`) at their laid-out height (today their design height)
- [x] R2.4 Lines and boxes in bands (#10)
  - [x] Images in bands: PNG or JPEG embedded in the report or read from a field (base64, `data:` URI, or a database blob), kept in proportion or stretched, in HTML, PDF, DOCX and the designer (#10)
    - [x] Pictures from a file a field names by a relative path, inside a picture folder set by hand (`data.setPictureFolder`, `--pictures`) or kept with a saved connection
    - [x] Odoo pictures kept in the filestore (`ir_attachment.store_fname`, the connection's folder `…/filestore/DATABASE`), WebP included
    - [x] Pictures much larger than their box sampled down to 300 dpi in PDF and DOCX
    - [ ] Pictures from a URL in a field (needs a download policy: hosts, size, time)
    - [ ] A picture folder for the session in the designer (today with a saved connection, or from the CLI)
    - [x] Pictures in XLSX (anchored over the cells), with barcodes
    - [ ] More formats: GIF, SVG (vector logos)
    - [ ] Crop to fill the box ("cover") and alignment inside it
  - [x] Text colour and background on text elements, fixed or from a formula
  - [x] DOCX: fill an element's whole box with its background
- [x] R2.5 Sub-reports (#11)
  - [ ] Repeat a subreport's header on the pages it continues on
  - [ ] Expose a subreport's totals to the parent (§8 "results to the parent")
  - [ ] Pass parent fields to the subreport's query as parameters (one query per parent row), besides links
  - [ ] Subreports in labels (columns across) and in page headers/footers
- [x] R2.6 PDF export through craft-libs `craft-pdf`, fonts through craft-fonts (#12)
  - [ ] Embed craft-fonts at build time (`CRAFT_FONTS_DIR` read by a `build.rs`, as the suite does) instead of finding fonts at run time
  - [ ] Font fallback per character (a CJK or Arabic value in a Latin report), using craft-fonts' script fonts
  - [ ] Fonts named in the report definition (family, italic), with the font choice in the designer (R3)
  - [ ] PDF in the browser build: fonts passed as bytes by the page
  - [ ] PDF/A for archiving (Krilla validators), document outline from groups, links
- [x] R2.7 XLSX and DOCX export — decided: `rust_xlsxwriter` and `docx-rs` from crates.io (MIT/Apache-2.0); GridCraft and WordCraft writers are tied to their apps' models (#13)
  - [x] Lines and boxes in DOCX (pictures anchored behind the text)
  - [ ] Diagonal lines in DOCX; cell borders for lines and boxes in XLSX
  - [x] Barcodes as images in DOCX
  - [x] Barcodes as images in XLSX
  - [x] A "data only" XLSX: detail rows as a table with a header row (no group or report bands), for further analysis (#13)
    - [x] Choose it in the designer's export: File ▸ Export Excel (data only)… (#13)
    - [x] Data only in CSV too: `"format": "csv"` with `dataOnly`, `--format csv --data-only`, File ▸ Export CSV (data only)… (#13)
    - [ ] The subreports' rows as tables of their own (XLSX sheets, CSV files)
    - [ ] Choose the CSV separator in the designer (today `,`; `;` and tab from the CLI and `report.render`)
  - [ ] One sheet per group, or per subreport, as an option
  - [ ] XLSX and DOCX in the browser build (the writers build for wasm; the clock-free path needs checking)
- [x] R2.8 Printing through craft-libs `craft-print` (#14)
  - [x] A print window in the designer (printer, copies, pages, two-sided, black and white, shrink to fit; Check shows the job)
  - [ ] The printer's own options (tray, paper type: `craft_print::printer_options`)
  - [x] Page ranges for PDF and DOCX exports too (`report.render` `pages`, `render --pages`) (#14)
    - [ ] A page range in the designer's export (today from the CLI, MCP and `report.render`)
  - [x] Mark commands that act outside the app (print, later publish) in the MCP tool list, and ask the user before an agent prints
  - [ ] Print progress and cancellation once the spooler has the job (craft-print reports Windows progress only)
- [x] R2.9 Paper sizes (A5, Letter, custom), landscape, multiple columns (§4 FR-PRINT-002) (#30)
  - [x] Columns filled across then down (needed by labels, R2.12)
  - [x] Different first page: page header and footer left out of page one (`hide_on_first_page`), for a title page (#30)
    - [ ] Other margins on page one, and a page header and footer of its own
- [x] R2.10 Conditional visibility and suppression of sections and elements, conditional page breaks (§4 FR-PRINT-004) — needs R2.2 (#31)
  - [x] Hide a band whose elements all come out blank (no formula needed): `hide_when_blank` (#31)
    - [ ] Charts, cross-tabs and subreports with no rows counted as blank
  - [ ] `keep_together` and the space estimate of a group that count only the bands that will show
  - [x] Conditional colour and background on elements (`color_formula`, `background_formula`)
  - [x] Text that can grow (wraps onto more lines and pushes down what lies below) and bands that can shrink (undrawn elements give their room back): `can_grow`, `can_shrink`
    - [ ] Measure with the fonts the PDF embeds (today Liberation Sans' widths, with 4 % spare)
    - [ ] Elements beside a grown text that grow with it (a table row's borders and backgrounds)
    - [ ] A grown band taller than the page split across pages (today it moves whole to a new page and runs past its end)
  - [ ] Conditional bold and format
  - [x] Page break after a band, and "new page after N rows": `page_break_after_if`, `rows_per_page` on the detail band (#31)
    - [ ] Rows per page counted per group (a new count at each group), and the last page's rows filled with blank lines (forms printed on pre-printed paper)
- [x] R2.11 Barcodes and QR codes (§4 FR-PRINT-003) (#32)
  - [ ] More symbologies on demand: Code 39, EAN-8, UPC-A, GS1-128 (FNC1), DataMatrix
  - [ ] QR numeric and alphanumeric modes (smaller symbols for digits and capitals)
  - [x] Warn when modules come out narrower than a printer can render (about 0.25 mm): `Document::warnings`, in every render's result (#32)
    - [ ] Show the layout's warnings in the designer's preview (today on export and in the CLI)
    - [ ] Warn in `report.validate` for a fixed-text barcode, without rendering
- [x] R2.12 Labels: detail repeated across a grid of labels per page (§18.5) (#33)
  - [ ] Start printing at a given label (to reuse a partly used sheet)
- [x] R2.13 Golden rendering tests: reference reports whose page count and geometry are checked on every change (§13, §15) (#34)
  - [ ] Add a golden PDF check once PDF export lands (R2.6): page count and text positions read back from the file
- [x] R2.14 `report.validate` command: structured diagnostics for a definition without rendering it (§11, §15) (#35)
  - [x] Check expressions once formula fields land (R2.2): syntax, unknown fields and functions, argument counts, undeclared parameters, cycles
  - [ ] Check formula types (text where a number is needed) from the data's column types

## R3 — Designer (owner: maintainers)
- [x] R3.1 `ui-egui` crate (L6) on craft-ui and the suite's egui fork; banded canvas with live preview (#15)
  - [ ] craft-ui's controls, icons, themes and panes (the first version uses plain egui on the suite's fork), and the suite's menu bar (craft-menu)
  - [ ] The suite's toolbars, as in WordCraft, GridCraft and DeckCraft, for the start screen and for styling fields (font, size, bold, alignment, colours, format) — suggested by Etienne on 2026-11-13
  - [ ] Bold and the report's fonts in the preview (egui's default fonts have no bold face; craft-fonts)
  - [ ] Render the preview off the UI thread for large data, with progress and Stop (R1.9)
  - [x] Parameters panel: values for the report's parameters, used by the preview and the exports
  - [x] Saving, testing and deleting connections from the designer (Data ▸ Connections)
  - [ ] Packaging: desktop entry, icon, RPM (as the suite's apps)
- [x] R3.2 Field list, drag-and-drop of fields into bands, property panel (#16)
  - [x] Groups, sort, named formulas and parameters edited in the designer (Report ▸ Groups, sort, formulas and parameters; `report.setStructure`)
  - [ ] Several elements selected at once; align, distribute, copy and paste
  - [ ] Band height dragged on the canvas (today in the band's properties)
  - [x] Barcodes edited in the panel; parameters in the structure window
  - [ ] Subreports edited in the designer (today in the file)
- [x] R3.3 Control channel (`--control PORT`, `reportcraft-cli send`) and offscreen snapshot, as in GridCraft (#17)
  - [ ] An MCP server connected to the running window (`reportcraft-cli mcp --connect PORT`), as GridCraft's
  - [ ] Snapshots without a window (an offscreen renderer for CI)
- [x] R3.4 Undo/redo for definition edits (#18)
  - [ ] Name each step in the menu ("Undo move element")
  - [ ] Keep the history with the file (today it lasts for the session)
- [x] R3.5 Interface translations through craft-i18n (#19)
  - [ ] Move `i18n/fr.tsv` to craft-i18n (`locales/fr/reportcraft.tsv`, with its `tools/sync_app.py`) and add other languages there
  - [ ] Remember the chosen language (craft-settings) and offer right-to-left languages once the layout mirrors
  - [ ] Translate engine messages (errors and diagnostics are English today)

## R4 — Formats and migration (owner: open)
- [x] R4.1 Odoo QWeb templates: edit visually and preview on sample data — decided 2026-11-14: import and preview, no writing back to QWeb; the format from Odoo's documentation only (#20)
  - [x] File ▸ Import Odoo QWeb template… in the designer, what isn't converted in the status line
    - [ ] Choose the template of a file that holds several (today the report template the import picks)
    - [ ] A window listing what wasn't converted, each finding leading to its element
  - [x] Nested loops (serial numbers under each line, payments under the lines) as subreports over datasets of their own, linked by `o.id` and the line's id; elements below a subreport follow its end
    - [ ] Several repeated loops in one band (today the first; the next is shown once)
    - [ ] Loops three deep (a nested loop inside a nested loop)
    - [x] A line's records shown inline (`', '.join(line.tax_ids.mapped('name'))`, taxes per line) as a text field
      - [ ] Values that aren't a field (`str(t.amount)`, formatted amounts) and the filter after `if` (today dropped)
    - [x] Lines grouped by section (`display_type == 'line_section'` rows with their total) as inner groups, subsections inside sections
      - [ ] The section total from `price_total` when the company's prices include taxes (today `price_subtotal`)
      - [ ] Older templates' subtotal row after a section's lines (`current_subtotal` summed in a `t-set`) as the group footer
      - [ ] An SQL snippet for `section_number` / `subsection_number` (a window count over the move's lines) in the import's notes
    - [x] Rows of the detail shown under exclusive conditions (a line's row and its collapsed form) take room only when shown: imported bands shrink (`can_shrink`), and text fields that end a line grow
  - [x] The letterhead of `web.external_layout` (company logo, address, footer) as page header and footer, and `web.internal_layout` as a one-line header; page headers and footers read the row their page starts or ends with
    - [x] Page numbers counted per document ("page 1 / 2" of each invoice), as Odoo prints them: groups that number their own pages (`restart_page_numbers`)
    - [x] The blocks a template hands the external layout (`address`, `information_block`, `layout_document_title`) placed as the layout does; Bootstrap grid rows side by side; the `contact` widget as name and address lines; a line's words under different conditions as one formula
      - [x] Grid columns hidden by their condition give their width to the others: boxes side by side (`Element::flow`), plain `col`s sharing the room, fixed ones moving left (#20)
        - [ ] Rows with a column pushed right (`ms-auto`), and rows inside a column, that flow too (today they keep their places)
        - [ ] Edit boxes side by side in the designer (today from a QWeb import or the file)
      - [ ] A blank line of a grid column closes up even when the column beside it has text there
      - [ ] The partner's country's address format (`res_country.address_format`; today street, street2, postcode and city, country)
      - [ ] Python calls in an address block (`o._get_document_partner_ident_line()`, the VAT line), shown as written today
    - [ ] The company's chosen layout (boxed, bold, striped…), colours, tagline (`report_header`) and footer text (`report_footer`)
    - [x] Totals in page headers and footers (the rows of the page: carried forward, page totals), as R2.2 gives them
      - [ ] For lines read through a subreport (an invoice's), see R2.2
  - [x] Table columns that ask for a share of the table (`w-100`, `w-50`…): an invoice's description takes what the others leave (#20)
    - [ ] Columns as wide as their values (today as their header, at least 20 mm), and widths written in `style` (`width: 30%`)
  - [ ] More Python expressions — `in (…)`, `not in`, `not (…)`, parentheses and `t-set` names for conditions done
    - [x] Arithmetic on fields as formulas (`line.price_unit * 1.2`, `round(…, 2)`, `abs`, `min`, `max`), comparisons between two fields
      - [ ] Text joined with `+`, `%` and `//`, method calls (`o.currency_id.round(…)`)
    - [ ] Odoo's `groups="…"` (shown to some users only) and `is_html_empty(…)`
  - [ ] Templates called from other modules (`t-call` to a file that isn't given), and `inherit_id` views applied
  - [x] An SQL query proposed for the columns the report reads (`o.partner_id.name` → joins on the Odoo model): `import-qweb --connection`, from the database's `ir_model_fields`, filtered by an `ids` parameter
    - [ ] Choose the connection, model and language in the designer's import (today from the CLI and `file.importQweb`)
    - [ ] Company-dependent fields (jsonb by company, read with the document's company) and datetimes in the user's time zone (UTC today)
    - [ ] Models whose table isn't named after them (`_table`), read from the database rather than assumed
    - [ ] Fields computed in Python (`amount_total_words`, `payment_term_details`): read NULL today, with a warning; labels (`display_name`, `tax_label`) read the record's name
      - [x] An invoice's tax totals (`tax_totals`, a dictionary): its stored amounts, and its tax lines summed by tax group; calls inside a table followed with their parameters (and a template made primary under another name); the one subtotal's loop read once; names nothing sets read as false; `.get('key')` and `'key' in dict`
      - [ ] Sale and purchase orders' tax totals (today an invoice's only)
      - [ ] Tax bases in the invoice's currency (today the tax lines' base, in the company's)
      - [ ] Payments printed with an invoice (`invoice_payments_widget`) and the amount due
    - [ ] Line domains other than an invoice's (`invoice_line_ids`), and a lines loop reached through a many2one (`o.partner_id.child_ids`)
- [ ] R4.2 Power BI text project format (PBIP/TMDL) import, from public documentation
- [ ] R4.3 Crystal Reports `.rpt` read-only import — **decision**: only if a clean-room route exists

## R5 — Dashboards (owner: maintainers)
- [ ] R5.1 KPI tiles, charts, pivot tables, filters
  - [x] Charts in reports: bars, line, pie of a field totalled by category, over the rows a band summarises (#23)
  - [ ] More charts: several series, stacked bars, scatter, axes with ticks and gridlines, legends placed at will
  - [ ] Charts in XLSX exports (native Excel charts through rust_xlsxwriter)
  - [x] Cross-tabs in reports: rows × columns, a field totalled in each cell, totals on the right and at the bottom
  - [ ] Cross-tabs that grow with their data (today they fit their element's height, with a "… N more" line), several values per cell
  - [ ] KPI tiles, filters and an interactive dashboard page
- [ ] R5.2 Odoo o-spreadsheet dashboard import (format from public documentation)

## Order and dependencies
R1.1 → R1.2 → R1.5; R1.7 after R1.1; R1.8 before R1.5. R2.1 before R2.6/R2.7; R2.2 before R2.10; R2.13 early, before layout grows (R2.3, R2.9). R3.1 needs R2.6 (shared fonts). R4 and R5 after R3.1.
