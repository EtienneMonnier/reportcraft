# Status

> **Last updated:** 2026-12-11 · Stage: foundation (pre-alpha)

## Works
- Report definitions in JSON, validated, with a format version.
- CSV data (quoted fields, separator detection, type inference).
- SQLite data (native builds): one read-only query per report, typed columns, row cap, 30 s time limit
  (`data.loadSqlite`, `reportcraft-cli render … --sqlite FILE --query SQL`).
- PostgreSQL data (native builds): one query in a read-only transaction, read through a cursor in
  batches, statement timeout, row cap; schema discovery across schemas (only what the user may
  read) and previews (`data.loadPostgres`, `data.describePostgres`, `data.previewPostgres`,
  `--postgres CONN` in `render`, `validate` and `schema`). A password left out of the connection
  comes from `PGPASSWORD`, else from the password file (`~/.pgpass`, `PGPASSFILE`; on Windows
  `%APPDATA%\postgresql\pgpass.conf`) read as libpq reads it, and ignored, with a note in the
  connection's error, when others may read it. Encrypted as libpq's `sslmode` says, in
  Rust (rustls): `prefer` (the default) and `require` encrypt without checking the certificate,
  `verify-full` also checks it against the system's authorities (or `SSL_CERT_FILE`) and the
  server's name, `disable` doesn't encrypt; saved connections keep their `sslmode`.
- SQL Server data (native builds, pure Rust through tiberius): one query, read through a stream,
  time limit (a TDS attention stops it on the server), row and memory caps; schema discovery across
  schemas (tables and views the login may read, columns, primary and foreign keys) and previews
  (`data.loadSqlServer`, `data.describeSqlServer`, `data.previewSqlServer`, `--sqlserver CONN` in
  `render`, `validate`, `print` and `schema`, with an ADO.NET connection string and the password in
  `SQLCMDPASSWORD`). SQL Server has no read-only transaction, so a query must be one `SELECT` or
  `WITH` with no word that writes, and runs in a transaction that is rolled back; a login with only
  `db_datareader` is the guarantee. Parameters are bound as `@P1`, `@P2`…; dates and times come as
  ISO text, as from the other databases. Encrypted with rustls: the certificate is checked unless
  `TrustServerCertificate=true` (saved connections use the same `sslmode` words as PostgreSQL).
- Saved connections: a SQLite file or a PostgreSQL or SQL Server host, port, user and database saved by name in
  the suite's settings file (craft-settings, `reportcraft/config.toml`, or `REPORTCRAFT_CONFIG_DIR`),
  the password in the system keychain (Secret Service, macOS Keychain, Windows Credential Manager),
  never in a file, a result or the query log. `data.connections`, `data.saveConnection` and
  `data.deleteConnection` (both change nothing without `"confirm": true`), `data.testConnection`;
  every SQLite, PostgreSQL and SQL Server command takes `"saved": NAME` instead of a path or connection string.
  CLI: `reportcraft-cli connections [list|save|delete|test]` (`--sqlserver`, `--password-stdin`), and
  `--connection NAME` in `render`, `validate`, `print` and `schema`.
- Reports that name their data: `data` holds a saved connection's name (never its address or
  password) and the report's query, plus queries for subreport datasets (`report.setData`).
  `data.loadReportData` runs them through that connection, all or nothing (`"connection"` runs them
  on another saved one); `report.validate` warns when the name isn't saved on this computer.
  `reportcraft-cli render REPORT.json` loads it without data options (`--connection NAME` alone
  swaps the connection; `--data`, `--sqlite`… still take precedence); the designer loads it when it
  opens the report, keeps the connection and query chosen in Data ▸ Load from a saved connection,
  and reloads it from the Data menu.
- SQLite schema discovery: tables, views, columns (declared and ReportCraft types, nullability,
  primary keys) and foreign keys, plus table previews (`data.describeSqlite`, `data.previewSqlite`,
  `reportcraft-cli schema --sqlite FILE [--table T] [--preview N] [--json]`).
- Banded layout: report/page headers and footers, nested groups, detail, sort, sum/count/avg/min/max,
  parameters, page breaks, "page N / M", counted per group when the group numbers its own pages
  (`restart_page_numbers`, "own page numbers" in the designer's structure window); HTML output, printable from a browser.
- PDF output (`report.render` with `"format": "pdf"`, `reportcraft-cli render … --format pdf --out
  FILE.pdf`) through craft-libs' `craft-pdf`: selectable, searchable text with embedded font subsets
  (any script the font covers, French spaces and accents included), measured right and centre
  alignment, lines, rectangles and barcodes as vectors, pictures embedded once however many pages
  show them. Fonts come from `REPORTCRAFT_FONT` /
  `REPORTCRAFT_FONT_BOLD`, a craft-fonts checkout (`CRAFT_FONTS_DIR`, Inter) or the system
  (Liberation Sans, DejaVu Sans, Noto Sans, Arial); characters the font lacks are reported as
  warnings. The same document gives the same file (no clock in the PDF).
- XLSX and DOCX output (`"format": "xlsx" | "docx"`, `--format xlsx|docx --out FILE`), written with
  `rust_xlsxwriter` and `docx-rs`. XLSX: one continuous sheet (the page header once, no page
  footer, no page breaks), a row per line of the report and a column per left edge, numbers,
  booleans and dates kept typed with Excel number formats from the element formats (`#,##0.00 "€"`,
  `0.0%`, `dd/mm/yyyy`; a yes/no as 1 or 0 under `"Oui";"Oui";"Non"`), bold, size and alignment kept. DOCX: the report's pages and margins, a
  paragraph per line at its height and a tab stop per item (left, right or centred as the item is
  aligned), so the text stays editable; a page whose lines overlap (a dashboard: KPI tiles, slicers
  and legends side by side) has its texts as frames placed where the layout put them; backgrounds, lines, boxes, barcodes and images are pictures
  anchored behind the text at their place (JPEG converted to PNG; diagonal lines are left out with a
  warning). Both open in GridCraft and WordCraft; the same report gives the same file. XLSX places
  images and barcodes as pictures anchored on the row of the line they stand beside (in a column
  of their own, the row grown to their height, text beside them centred), makes each chart a
  native Excel chart placed the same way (see Charts), and leaves lines and boxes out with a
  warning.
- A "data only" XLSX (`"dataOnly": true` with `"format": "xlsx"`, `render --format xlsx
  --data-only`, File ▸ Export XLSX (data only)… in the designer): the detail rows alone, as an Excel table (header row with filters, banded rows,
  header frozen) for further analysis. Columns: the group fields (unless the detail shows them),
  then each field, formula, total or parameter of the detail band from top to bottom and left to
  right, headed by the text above it in the innermost group header, the page header or the report
  header (else the field's name or the formula); values typed with their number format, rows in
  the report's order, rows the detail band hides left out, elements it hides blank.
  The same rows as CSV (`"format": "csv"` with `dataOnly`, `render --format csv --data-only
  [--separator ";"]`, File ▸ Export CSV (data only) ▸ comma, semicolon, tab or vertical bar): RFC 4180, numbers, booleans and dates raw
  (`1234.5`, `TRUE`, `2026-12-05`) for other tools, text that a spreadsheet would run as a formula
  (`=…`, `+…`, `-…`, `@…`) made plain with a leading `'`.
- Some pages only in an export: `"pages": "1-3,5"` with `report.render` (HTML, PDF, DOCX and JSON;
  `render --pages 2-3` in the CLI, File ▸ Pages in the designer), as printing takes them. The pages keep their numbers ("3 / 5"
  stays so); an XLSX is one continuous sheet and refuses it.
- Printing through craft-libs' `craft-print` (CUPS `lp` on Linux and macOS, the Windows print API):
  `file.printers` lists the printers, `file.print` renders the report to PDF and sends it with
  printer, copies (1–99), collation, duplex, grayscale, exact size or shrink to fit, and page ranges
  (`"1-3,5"`, `"8-"`). Nothing is sent without `"confirm": true`: otherwise the result shows the
  job it would send. CLI: `reportcraft-cli printers`, `reportcraft-cli print … [--printer NAME]
  [--copies N] [--duplex long|short|off] [--grayscale] [--fit] [--pages 1-3,5] [--dry-run]`.
- Text colour and background on elements (`style.color`, `style.background`, `#rgb` or `#rrggbb`),
  fixed or for each row from a formula (`color_formula`: `IF([amount] < 0, "#c00", "")`; a result
  that isn't a colour keeps the style's), in HTML, PDF, DOCX and XLSX. Bold for each row from a
  formula too (`bold_if`: `[amount] > 1000`; TRUE bold, FALSE plain, anything else the style's),
  in the designer's properties ("Bold if").
- Charts (`"kind": "chart"`): bars, a line or a pie of a field totalled (sum, count, average,
  min, max) by category over the rows the band summarises, with a title, values in the element's
  format and a legend with shares for pies; drawn in HTML, PDF, DOCX and the designer's preview;
  in XLSX, native Excel charts (columns, stacked columns with each stack's total over it, carried
  by a line with no stroke over a "Total" column, 100 % stacked columns, lines with markers, pies
  with their shares) in the colours, format, scale, legend and data labels drawn, read from their totals
  written on a sheet of their own ("Chart data", named in the report's language: a table per
  chart, its title, the category and series as headings, the totals typed in the chart's
  format), the parts a highlighted chart fades in their faded colour, their labels dark; inserted and edited in the designer. Bars and lines take
  a value scale (`axis`, on for charts drawn in the designer): round steps (1, 2, 2.5 or 5 times a
  power of ten, at least 6 mm apart) written in the chart's number, currency or percent format
  with the decimals the step needs, a light gridline across at each, below zero too; the totals
  over the bars can be left out (`hide_values`, "data labels" in the designer), and totals under
  bars that go below zero get their own room above the categories' names. Names wider than
  their slot take two lines, cut between words, when they fit whole on two lines or the slots are
  10 mm wide (a word still too long ends with "…"). Names that don't fit so are tilted at 45°,
  whole, each ending under its category and reading up to it: every name when each slot has a
  tilted line's room across, else every other or every few (31 dates on 85 mm: every other day).
  They take the room of the longest, at most 40 % of the chart's height (a longer name is
  shortened with "…"), and the plot moves right, by at most a quarter of the chart, so that the
  first hangs inside the chart. Short names that fit level every few categories (days of the
  month as numbers), as many as tilted names would show, stay level, evenly spaced and centred
  under their category, from the first that stays inside the chart. Tilted names are turned text
  in every writer: PDF, HTML (a CSS turn), DOCX (turned text boxes), the designer's preview (a
  click on one picks along its turned line); XLSX charts are Excel's own, which tilts its names
  itself. With `series` (a
  field), bars and lines split each category's total by that field's values: a bar per series
  side by side in the series' colour, or stacked (`stacked`: those above zero upwards, those below
  downwards, each total in white inside its part when it fits, and the stack's total over it, or
  under it when it is all below zero; with `percent`, each part as its share of the category's
  total, every bar as tall as 100 % and the scale in percent), a line per series that breaks
  where a category has no total, and a legend of the series above the plot (on up to three lines).
  A click on a legend entry filters on its series; a chart of the report header or footer
  highlights a filter on its series as on its category (the others faded, every one kept).
  The legend goes where `legend` says: above the plot (the series' default) or below the names,
  in a column left or right of the plot or pie (a pie's default: right), or nowhere (a pie then
  centred); in XLSX too, and in the designer's panel ("legend").
  With `line` (a field, its own function and format, plain numbers by default), bars or lines
  get another value drawn as a line over them on a scale of its own on the right, in as many
  round steps as the scale on the left so that both share its gridlines; it takes the colour
  after the series' and its entry in the legend (a stroke through a point, as every line's
  entry now is). Its values make way for the bars' (under its point, else left out). In XLSX
  it is a line on the secondary axis, its totals in a column of their own; the designer's
  panel has it under "line, right scale".
  A scatter (`chart: "scatter"`) puts each category at two totals: `x` (a field, its own
  function and format) across and `value` up, each on a scale over its own values (zero not
  added), with gridlines both ways and the fields named beside them; a series field gives a
  point per category and series, a colour each and a legend. Each point's name is written
  beside it (right, left, above or below, wherever it overlaps no other point or text; left
  out otherwise). A click on a point or a name filters on its category, and a report-level
  scatter highlights a filter (the others faded). In XLSX it is a native scatter chart, the
  points named by their category's cell; the designer's panel has "scatter" and an "x axis" row.
  With `more_values` (fields), the series are `value` and those fields instead, each totalled by
  the chart's function and named by its field (sales and costs side by side, cost and margin
  stacked to the price, a line each); their legend picks nothing, and a split field beside them
  is ignored (`report.validate` says so). The designer's panel adds them under "more values".
  A blank value (null, empty, or spaces only) is one category or series named "(blank)" in the
  report's language ("(vide)", "(leer)"…), as are blank cross-tab headings and a slicer's line
  for them, listed last; a click on one filters on the blank value and keeps every blank row.
  The designer's panel has the series field, "stacked" and "100 %" for bars.
- KPI tiles (`"kind": "kpi"`, Insert ▸ KPI tile in the designer): a field totalled (sum, count,
  average, minimum, maximum) over the rows the band summarises, in large type fitted to the tile
  under its caption, grouped with 0 or 2 decimals when it has no format; with a `target`, the
  share reached below it, the total green when it is reached and red when not (the other way round
  with `lower_is_better`), the word "Target" in the report's language. The target is a number or
  a formula worked out over the rows the tile totals, as a formula element of its band would be
  (`"SUM([budget])"`, `"PARAM(\"goal\")"`, `"COUNTA([item]) * 250"` per group); a result that
  isn't a number leaves the tile without a target. The designer's panel chooses none, a number
  or a formula. With a `trend` (a date field and a period: day, week from Monday, month, quarter
  or year), the tile shows the last period's total with its name beside the caption
  ("Revenue · Nov 2026"), the change from the period before ("▲ 25% vs Oct 2026", an arrow
  drawn as a shape, green or red the way `lower_is_better` says) and a sparkline of every period
  since the first (at most 120; a period without rows sums and counts 0, an average breaks the
  line). A short tile gives up the sparkline, then the change. Periods are named in the
  report's language (`nov. 2026`, `T4 2026`, `S48 2026`). The panel has a "trend" row.
- Filters in the designer's preview (cross-filtering): a click on a chart's bar, point, pie wedge
  or legend, or on a cross-tab's row or column heading, filters every band, total and chart of the
  report on that value; Ctrl+click adds or removes a value; the filters show as chips above the
  preview (a click removes one, Clear filters all). They narrow what is shown and printed, never
  the report file. `view.setFilter` / `view.clearFilters` / `view.filters` from the CLI, the MCP
  server and the control channel.
- Slicers (`"kind": "slicer"`, Insert ▸ Filter control): the values of a field over all the data, in
  ascending order under a caption, each with a box ticked when the viewer's filters keep it; a click
  on one filters the report as a click on a chart does. Filters apply after named formulas and
  subreport results, so they may name those too; `reportcraft-cli render|print --filter FIELD=VALUE`
  sets them from the command line. `"display": "dropdown"` shows a slicer as one box with the
  values kept ("All" without a filter, "Annecy +2" when they don't fit) and an arrow;
  `"display": "range"` as the two bounds kept, over a track of the field's days (dates) or numbers
  with the part kept in colour. A click on either in the preview opens a small window: the values
  to tick, or two sliders and Clear. Range filters (`view.setFilter` with `from` and `to`, numbers
  or dates compared by the day, either left open; `--range FIELD=FROM..TO` in the CLI) keep the
  rows between both bounds; blanks are left out. The panel's "shown as" chooses the display.
- Bookmarks: the viewer's filters saved in the report under a name (`"bookmarks"`, at most 64,
  each named once whatever the case): `view.saveBookmark {"name"}` saves them (an edit that can be
  undone; a bookmark of that name is replaced; without filters, a bookmark that shows every row),
  `view.applyBookmark` puts its filters in place of the viewer's, `view.removeBookmark` and
  `view.bookmarks`. In the designer they show above the preview: a click applies one, its menu
  removes it, and a name field with "Save as bookmark" beside the filters saves them.
  `reportcraft-cli render|print --bookmark NAME` applies one before `--filter` and `--range`, which
  then replace its filter on their field. `report.validate` warns about a bookmark's filter on a
  field the data doesn't have (ignored when applied).
- Interactive HTML (`report.render {"format": "html", "interactive": true}`,
  `reportcraft-cli render --interactive`, File ▸ Export interactive HTML… in the designer): one
  page whose clicks filter the report as the preview's do. A click on a chart's bar, point, wedge
  or legend, on a cross-tab's heading or on a slicer's line shows the report filtered on it, a
  second click shows it whole again; a drop-down slicer opens its values ("All" first); the
  report's bookmarks are buttons above the page, and the filters shown are chips (× takes a
  click's filter away). Every view is laid out ahead and written in (each set of filters once):
  the page as exported, each bookmark, then a click away from each, at most 100 views and 1,000
  pages (1,000 clicks looked at from each), the clicks left over doing nothing, with a warning. One value at a time: Ctrl+click and
  range slicers stay in the designer. The bar and the lists are not printed; without script the
  first view shows. Every page, so not with `pages`.
- Highlighting: a chart of the report header or footer whose category the viewer filters on keeps
  every category, over the rows the other filters keep, and fades those its filter leaves out (the
  chart a filter was picked from stays whole, to pick another); the rest of the report stays filtered.
- Dashboard pages: `"fit_to_content": true` in the page setup (Report ▸ "One page fitted to its
  content" in the designer, `report.setProperties`) lays the report out on one page as wide as its
  elements with the margins around them (an element past the paper widens it, without the "past
  the right margin" warning) and as tall as its bands, the page footer right below the last one;
  page breaks of every kind are ignored and the page has one column. The PDF, DOCX and HTML
  exports and the preview take that page size. Content taller than 5 m is cut into pages of 5 m,
  with a warning. The designer shows the size the preview gave the page ("page 141 × 52 mm") and
  widens its canvas to the elements placed past the paper.
- Cross-tabs (`"kind": "crosstab"`): one line per value of a field, one column per value of
  another (ascending, at most 40 columns), each cell a field totalled over its rows, totals on the
  right and at the bottom, in the element's format; cells stay numbers in XLSX. With "can grow"
  (`can_grow`, ticked for the cross-tabs the designer inserts) they show every line, up to
  10,000, past their box: on the next pages or columns under their column headings again, each
  part framed, the totals line with the last line (never alone), and what lies below them in
  their band follows their end, as below a subreport. Otherwise, and in page headers and
  footers, they fit their element's height: lines that don't fit are summed up in a "… +N" line.
  Their "Total" is the report language's ("Gesamt", "Totaal", "Totale"). A cell can hold up to
  8 totals (`more_values`, each a field with its own function and format), one under the other
  on each line and in the totals line, named in a column after the line headings by their field
  and, unless a sum, their function in the report's language ("amount (count)", "jours
  (moyenne)"), with a light rule between lines; when a value has no format of its own, it is
  written in the element's, counts as whole numbers. A line's totals never split across pages.
  A count's cells carry no number format to spreadsheets (it used to take the element's).
- Lines (horizontal, vertical, diagonal) and rectangles (border, fill) in any band, drawn as SVG in
  the HTML output; colours are `#rgb`/`#rrggbb` only.
- Pages: A3, A4, A5, Letter, Legal or custom sizes, portrait or landscape, 1 to 16 columns with a
  gap (group and detail bands flow down a column then the next; report and page headers and
  footers span the page); page headers and footers can be left out of the first page
  (`hide_on_first_page`, "not on the first page" in the designer), for a title page.
- Barcodes: Code 128, Code 39 (capitals, digits, space and `-.$/+%`; modulo 43 check character
  with `check`), EAN-13, EAN-8, UPC-A and UPC-E
  (check digit added or verified) and QR code (UTF-8, levels L/M/Q/H,
  versions 1–40; digits alone in numeric mode, capitals and `$%*+-./:` in alphanumeric mode, for
  smaller symbols), from a field or a fixed text, drawn as SVG with their quiet zone; a value the
  symbology can't hold is written as text. Every symbology was checked with an independent decoder
  (zxing-cpp), from the encoder and from a rendered page. A barcode whose bars or squares come out
  narrower than 0.25 mm (too fine for most printers and scanners) gets a warning, once per element,
  in every render's `warnings` (and the laid-out document's), and above the designer's preview;
  `report.validate` warns about a fixed-text one without rendering.
- Images (`"kind": "image"`): a PNG, JPEG, WebP or GIF picture (a GIF's first frame) embedded in the report (`data`, base64
  in the file) or read from a field of the current row: base64 text, a `data:` URI, a SQLite,
  PostgreSQL or SQL Server blob holding a picture (handed over as a `data:` URI), or a path
  relative to the picture folder. The picture folder is kept with a saved connection
  (`"pictures"`, `connections save … --pictures DIR`, the Connections window) and applies to rows
  read through it, or is set for the session (`data.setPictureFolder`, `--pictures DIR`; not for
  MCP agents limited to saved connections). For Odoo it is the database's filestore
  (`…/filestore/DATABASE`), and the field `ir_attachment.store_fname`. Only files inside the
  folder are read (no `..`, no absolute path, no link leading out), 512 MB at most per render.
  Pictures are kept in proportion in their box (`"fit": "contain"`, the default), fill it with
  what overflows cut off (`"cover"`, a photo in a square), or are stretched (`"stretch"`);
  `"anchor": "start" | "end"` puts them left or top, right or bottom (centred by default), or
  keeps that part when they cover the box; at most 16 MB and 50 million pixels each. Drawn in HTML, PDF, DOCX and
  the designer's canvas and preview; one much larger than its box needs is sampled down to 300 dpi
  in PDF and DOCX. A blank or unreadable value draws nothing, and a picture damaged past its
  header is left out of the PDF and DOCX with a warning. Insert ▸ Image asks for a file to embed;
  the properties panel switches between an embedded picture and a field.
- Labels: `column_order: across` fills a row of columns with detail bands, then the next row;
  group headers and footers start a new row. A partly used sheet: `"skipLabels": N` in
  `report.render` and `file.print` (`--skip-labels N` in the CLI, "Labels already used" in the
  designer's print window, and in its File menu for the PDF, HTML and Word exports of a report in
  columns) leaves the first N positions of page one empty, row by row across or
  column by column down; more than the page holds is an error.
- Group pagination: a group header kept with its first row (`keep_with_next`: never alone at the
  bottom of a page or column), a detail band kept with what closes after a group's last row (its
  footers, and the report footer after the last row: a total never alone at the top of a page), a
  subreport's report header kept with its first band (column titles never end a page alone), keep
  a group on one page when it fits (measured as it will show: hidden bands take no room, grown
  text its grown height), repeat its header on the pages it continues on, start each group
  on a new page, keep at least N of a group's rows together where it starts (with its header) and
  where it ends (`min_rows`: widow and orphan control, "rows together" in the designer's structure
  window; rows measured as they will show, grown or hidden); never a blank page or an endless break. `report.validate` warns about
  `keep_with_next` where it is ignored (page bands, footers), and `min_rows` in labels across.
- `report.validate` / `reportcraft-cli validate`: every error and warning with its location (unknown
  fields, text totals, undeclared parameters, elements past the margin or their band, totals in page
  headers), checked against the loaded data's columns.
- Formats on fields and totals: number (decimals, grouping), currency (symbol before or after),
  percent, date (locale pattern or `strftime` pattern; ISO, SQL and RFC 3339 inputs, and dates
  stored as numbers with `from`: Unix seconds or milliseconds, Excel serials, typed as dates in
  XLSX), following the
  report's `locale` (`en`, `en-US`, `en-GB`, `fr`, `fr-CH`, `de`, `de-CH`, `es`, `it`, `nl`, `pt`), day and
  month names included (`%A %-d %B` writes "mercredi 11 novembre" in `fr`); yes/no (`Oui`/`Non`
  in French, or the texts given, for a boolean, 1 or 0, `true` or `false`) and text (upper, lower
  or title case, a prefix and a suffix that a blank value doesn't show), both in the designer.
  Numbers are rounded as spreadsheets and the `ROUND` formula round them: half away from zero, on
  their first 15 significant digits (2.5 → 3, 6.25 → 6.3, 2.675 → 2.68), in formats, chart
  scales and labels, pie shares and KPI targets' shares.
- Typed parameters: text, integer, number, boolean, date, date range; allowed values, several
  values, required, defaults; checked before rendering, listed by `report.parameters`, shown with
  formats (a date range writes both ends).
- Parameters in queries, bound and never spliced: `:name`, `:range.from` / `:range.to`, `IN (:list)`
  (`data.loadSqlite`, `data.loadPostgres` and `data.loadSqlServer` take `params`; the CLI's `--param`
  reaches the query).
- Query log: every SQLite, PostgreSQL and SQL Server query the session ran, with its start time, target
  (file, or `user@host:port/database`, never the password), SQL as sent, bound values, duration and
  row count or error; the newest 200 are kept (`data.queryLog`, `data.clearQueryLog`,
  `--query-log` in `render` and `validate`, printed to stderr even when the query fails).
- Subreports: a `subreport` element lays out another report over a named dataset (loaded with
  `"dataset": name`, `data.datasets`; CLI `--sub NAME=FILE.csv`, `--sub-query NAME=SQL`), with
  links that keep the rows matching the current row (`1` matches `"1"`; a missing value matches
  nothing). It flows below its band across columns and pages, band by band; with no rows it is
  hidden (or shows its headers and footers); a missing dataset is an error; reports nest 3 deep.
  Elements of the band below a subreport follow its end (a total under a list of payments).
  `repeat_header` prints its report header (column titles) again at the top of each page or
  column it continues on. The designer's properties set its dataset (among those loaded), its
  links (a dataset column = a field of the report) and both options. `report.validate` checks subreport fields and links against the datasets; `data.preview` shows
  a dataset's rows. A subreport hands its parent totals of the rows it shows for each parent
  row (`results`: `{"name": "paid", "function": "sum", "field": "amount"}`, the field a dataset
  column or one of its own formulas): fields of the parent's rows, computed before its named
  formulas, so `[total] - [paid]`, group totals, sorting and conditions read them (a sum or
  count over no rows is 0). Set in the designer under the subreport's links ("Add a result"),
  listed with the fields; `report.evaluateFormula` sees them.
- Query cache: a load with `cacheSeconds` reuses the same query's rows (same source, SQL, values
  and limits) read less than that long ago; at most 8 results and 1 GiB are kept, for the session
  (`data.clearCache`). Loads and `report.render` answer `refreshedAt`; reports can show it
  (`refreshed_at` content) and when they were rendered (`printed_at`), in the locale's date and time
  or a date format. Loaded rows are shared, so a command no longer copies them.
- Cancellation and limits: a running query or render stops on request (`Session::cancel_handle`;
  MCP `notifications/cancelled`), SQLite through its progress handler, PostgreSQL by a cancel sent
  to the server, SQL Server by an attention on its connection; time limits on queries (30 s) and renders (120 s), memory limit on the rows read
  (1 GiB by default), all configurable (`timeoutSeconds`, `maxMegabytes`, CLI `--timeout`,
  `--max-memory`). A stopped command leaves the session as it was.
- Formulas, Excel-style (`reportcraft-expr`): named formulas (`formulas: [{name, expression}]`) are
  fields of every row, usable in elements, groups, sort, totals, links and other formulas (in
  dependency order; a circle is an error), and may total the rows of their row's innermost group
  (the whole report without groups): `[amount] / SUM([amount])` as a field, to sort, filter or
  group on; `formula` elements compute over the current row and the
  rows their band summarises (`[amount] / SUM([amount])` is a share of the group in the detail
  band). Operators `+ - * / ^ % &` and comparisons with Excel's precedence; 65 functions: logical
  (`IF`, `IFS`, `SWITCH`, `AND`, `OR`, `NOT`, `IFERROR`, `IS…`), maths (`ROUND`, `ROUNDUP`,
  `ROUNDDOWN`, `INT`, `MOD`, `POWER`, `SQRT`, `ABS`, `SIGN`), aggregates (`SUM`, `AVERAGE`, `COUNT`,
  `COUNTA`, `MIN`, `MAX`, `SUMIF`, `COUNTIF`, `AVERAGEIF` with `">10"`, `"<>"`, `"Ly*"` criteria;
  running totals `RUNNINGSUM` and `RUNNINGCOUNT` up to the current row of the group, or of an outer
  group (`RUNNINGSUM([amount], [region])`, starting again where the field changes) or the whole
  report (`RUNNINGSUM([amount], "report")`, also read by page headers and footers: carried
  forward), computed once per group or per report),
  text (`CONCAT`, `LEFT`, `MID`, `SUBSTITUTE`, `FIND`, `SEARCH`, `PROPER`, `TRIM`…), dates (`DATE`,
  `EDATE`, `EOMONTH`, `DATEDIF`, `DAYS`, `WEEKDAY`, `ISOWEEKNUM`, `TODAY`/`NOW` from the render's
  clock…), pages (`PAGENUMBER()`, `TOTALPAGES()`: counted per group when the group numbers its own
  pages; the report is laid out again when the page count is shown, so `"Page " & PAGENUMBER() &
  " of " & TOTALPAGES()` or a footer shown only on the last page work) and `PARAM("name")` (typed; `PARAM("period.from")` for a range's ends). Blanks, errors
  (`#DIV/0!`, `#VALUE!`, `#NAME?`, `#NUM!`, `#N/A`) and `IFERROR` behave as in Excel; dates are
  their own values (a date plus days, a date minus a date). Numbers written into text follow the
  report's locale (`"Average " & 10.8` is `Average 10,8` in French), and `TEXT(value, "#,##0.00 €")`
  or `TEXT(date, "dddd d mmmm")` takes Excel format codes, written with `.` and `,` as in English
  Excel and shown with the locale's separators and day and month names. `report.validate` reports syntax
  errors with their position, unknown fields, argument counts, undeclared parameters and cycles,
  and warns about a text field given where a number is needed (`[item] * 2`, `SUM([item])`,
  `ROUND([item], 1)`);
  `report.evaluateFormula` tries a formula on the loaded rows.
- Conditions (formulas): `visible_if` on bands (a hidden band takes no room) and on elements (their
  room stays), `page_break_before_if` and `page_break_after_if` on bands (after: what follows starts
  a new page, never a blank page at the end; a report header on a page of its own), and
  `rows_per_page` on the detail band (rows, or labels, on a page; a group starting on a full page
  starts the next one, header included), with `fill_rows` to fill the page with blank rows (the
  band's lines and boxes) after each outermost group, for forms. TRUE or a non-zero number holds; FALSE, 0 or a blank
  doesn't; an error never hides a band or element and never breaks a page. Hidden rows still count
  in their group's totals. A hidden page header takes no room, a hidden page footer keeps its room.
  `report.validate` checks the conditions as formulas. Without a formula, `hide_when_blank` hides a
  band whose fields, formulas, totals and parameters (and barcodes and pictures read from a field,
  charts and cross-tabs with no rows to sum up, subreports with no rows) all come out blank or hidden, its fixed text and lines with it ("hide when blank" in the
  designer's band properties).
- Text that grows and bands that shrink, per row: a text element marked `can_grow` wraps onto
  more lines (at its line breaks, then between words, a word wider than the box between letters)
  and pushes down what lies below it in its band, which grows; a band marked `can_shrink` closes up
  the strips only undrawn elements cover (hidden by `visible_if`, or text with nothing to show).
  Widths are measured with Liberation Sans' metrics (Arial's), keeping 4 % spare for another font.
  Each wrapped line is an item of its own, so every writer shows it. Both are checkboxes in the
  designer's properties (`can_shrink` also in `report.setBand`). An imported QWeb template's bands
  shrink and its text fields that end a line grow, as the HTML collapses empty blocks and wraps.
- Boxes side by side (`flow` on elements: a row number, the box's edge and width, whether it
  grows): for each row, a box whose elements are all hidden gives its width up; the boxes after it
  in its row move left and those that grow share the room in proportion to their widths (their
  elements widened with them, text that can grow wrapping at that width). Subreports keep their
  place.
- MCP agents work within what the user set up (§11): `reportcraft-cli mcp` reaches databases only
  through saved connections and can propose, but not confirm, printing or changing a connection
  (`--allow-paths`, `--allow-actions` widen it). Every tool carries MCP annotations (read-only,
  edits the session, or acts outside the application).
- Designer (`cargo run -p reportcraft`, R3.1, R3.2): opens the sample, a report file, CSV data or
  rows from a saved connection; shows every band to scale with its elements (`[field]`,
  `SUM([amount])`, `=formula`…); fields and parameters dragged from the field list onto a band,
  elements moved (into another band too) and resized with the mouse on a 0.5 mm grid, a band's
  height dragged by its bottom edge (never above its lowest element),
  the selected element moved with the arrow keys (0.5 mm, 5 mm with Shift),
  several elements selected (Shift or Ctrl+click, a rectangle dragged over the canvas's background;
  a click there clears it) and moved, nudged or deleted together in one undo step
  (`report.setElements`, `report.removeElements`; the panel edits the last one clicked),
  lined up on the selection's outer edges or its middle (Edit ▸ Align: left, centre, right, top,
  middle, bottom; heights in each element's own band) or spaced out with equal gaps (Edit ▸ Space
  evenly: across, down), one undo step each (`report.alignElements`, `report.distributeElements`),
  one or several elements cut, copied, pasted and duplicated in one undo step (Edit menu,
  Ctrl+X/C/V/D; a paste goes into the selected band, beside the original in its own band; several
  keep their arrangement, and those copied from several bands go back into their own;
  `report.addElements`; the system clipboard carries them as JSON to another window), deleted with
  Delete, inserted from the Insert menu (text, field, formula, total, page number, line, box); the
  properties panel edits the selected element (position, size, content, style, colours, format,
  conditions), band (height, conditions, keep with next) or the report (title, language, paper,
  orientation, margins); a window edits the groups, sort, named formulas and parameters
  (`report.setStructure`), the field list takes values for the parameters, and Report ▸ Check lists
  `report.validate`'s findings; File ▸ Print… prints (printer, copies, pages, two-sided, black and
  white, shrink to fit; Check shows the job without sending it); Data ▸ Connections… saves, tests
  and deletes SQLite, PostgreSQL and SQL Server connections (the password to the keychain); barcodes, images and charts are inserted and
  edited like the rest; previews the rendered pages live after every change; saves the report and
  exports PDF, HTML, XLSX and DOCX. Undo and redo (Edit menu, Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y)
  every change to the report, also as `edit.undo` / `edit.redo` for the CLI and MCP (100 steps).
  The Edit menu names the step ("Undo Move element"; a command's label, or the designer's name
  for a canvas move or resize), and `edit.undo` / `edit.redo` answer it as `step`.
  The interface follows the system's language, `--lang CODE`, or the one chosen in View ▸ Language,
  remembered for the next start in the settings file beside the saved connections; through
  craft-i18n's catalogs embedded at build time (`CRAFT_I18N_DIR=…/craft-i18n`; English without
  them); French is complete (ReportCraft's own strings in `i18n/fr.tsv`, the shared ones in
  craft-i18n). `--screenshot FILE.ppm` saves the window and quits. `--control PORT` lets scripts and agents drive
  the open window over 127.0.0.1 (a token in a file only its user can read; `reportcraft-cli send
  PORT METHOD [JSON]`): any engine command run as an agent would (saved connections only, no
  confirmed external action), `ui.state`, `ui.screenshot`, `app.quit`.
- Odoo QWeb report templates imported (File ▸ Import QWeb template… in the designer,
  `file.importQweb`, `reportcraft-cli import-qweb FILE.xml
  [--template ID] [--out REPORT.json] [--sample-data ROWS.csv]`): the file's report template is
  chosen (the wrapper that loops over `docs`, following `t-call`s to templates of the same file),
  the document loop becomes a group starting a new page, the first loop of a document's table the
  detail band, what comes before it the group header and after it the footer. Fields (`t-field`,
  `t-esc`, `t-out`, Odoo's `formatLang`/`format_date`…; two values separated by a space keep it,
  `1 Units`), `t-if`/`t-elif`/`t-else` as conditions
  (calculations on fields such as `line.price_unit * 1.2` or `round(o.amount_total - o.amount_residual, 2)`
  as formulas, with two decimals when they read an amount; truth tests, flags such as `is_…`/`collapse_…` by their value, comparisons with a literal or between fields, `in (…)` and
  `not in`, `and`/`or`/`not`, parentheses), `t-set` names for paths and for conditions
  (`is_section = line.display_type == 'line_section'`), headings, bold, alignment classes
  (including the printed branch of `t-attf-class`, so `d-none` cells for the screen are left out),
  tables with their header row, in equal columns unless a cell asks for a share of the table
  (`w-100`, `w-50`…: an invoice's description takes what the others leave, each as wide as its
  header, at least 20 mm), pictures from `image_data_uri(field)`, Odoo's barcodes
  (the `barcode` widget, `/report/barcode/TYPE/…` and `?barcode_type=…&value=…` pictures of a
  field, or of fields and text put together, read through a named formula `barcode_value_N`) as
  barcode elements of the same symbology and size, also in table cells (pictures and
  barcodes go in their cell's column, below its text, no wider than the cell). Cells
  under `t-if`/`t-elif`/`t-else` (on a `t` around them) are alternatives starting at the same
  column, a computed `colspan` fills the row, and spans that are alternatives in a cell
  (amount without or with taxes) are laid over each other, each under its condition.
  Odoo's title lines (`display_type` `line_section` and `line_subsection`) group the lines: a
  group per section, and per subsection inside it, on `line.section_number` and
  `line.subsection_number` (numbers the query gives: 0 before the first title, then 1, 2…), whose
  header is the title's row in bold, its total (`section_subtotal`, `_get_section_totals`) the
  sum of `line.price_subtotal` over the group; the title lines take no room among the lines.
  Records joined into a text (`', '.join(line.tax_ids.mapped('name'))`,
  `', '.join(t.tax_label for t in line.tax_ids if …)`, directly or through a `t-set`) read one
  text column named after them (`line.tax_ids.tax_label`), which the query fills with
  `string_agg`; the separator is given in the import's notes.
  Sample rows give fields compared with a text that text (`o.state == 'posted'` → `posted`) and
  start each document with a section.
  Columns are named as the template writes them (`o.partner_id.name`, `line.quantity`); sample
  rows (two documents of three lines) preview the report at once. Odoo's `web.external_layout`
  becomes a letterhead of each document's company (logo, name and address in the page header;
  phone, e-mail, website and page numbers in the footer), `web.internal_layout` a one-line page
  header (date, company, page numbers); each document numbers its own pages ("page 1 / 2" of
  each invoice). The blocks a template sets for the external layout (`address`,
  `information_block`, `layout_document_title`) are placed as Odoo places them: the information
  block on the left half, the recipient's address on the right, the title as a heading below.
  A partner shown with the `contact` widget is a line per part (name with its company's, street,
  second street, postcode and city, country, and phone or e-mail when listed). Bootstrap grid
  rows (`row` of `col`, `col-6`, `offset-1`, `ms-auto`) sit side by side, and a column hidden by
  its condition gives its width up as Odoo leaves it out (an invoice's dates, origin and
  reference share the row): the plain `col`s left share it, fixed ones move left. Words of a line shown
  under different conditions (an invoice's title by type and state, then its number) are one
  formula, each under its condition. A loop inside a document's or a line's (serial numbers
  under each line, payments under the lines) becomes a subreport over a dataset of its own (named
  after the loop, `o_payment_ids`), linked to the document and the line by `o.id`/`line.id`, with
  sample rows (two items each; `import-qweb --sample-data ROWS.csv` writes them to
  `ROWS.NAME.csv`). What isn't converted (Python calls, a second repeated loop in a band, loops
  three deep) is listed by template line and shown in place as `{expression}`.
  With `--connection NAME` (a saved PostgreSQL connection to the Odoo database; `--model`,
  `--lines`, `--lang`), the report also gets the queries that fill those columns, written from the
  database's own description of its fields (`ir_model_fields`, read model by model): many2one
  fields as joins, related fields followed, translated fields in the language (English when
  missing), records joined into a text with `string_agg` in their sequence, pictures as their
  attachment's file, section numbers as window counts, lines in their sequence (an invoice's
  without its tax lines), and one query per nested loop; the documents are those of a required
  `ids` parameter (`render REPORT.json --param ids=7`). The model comes from the file's report
  action when it has one. Fields computed in Python read NULL, each with a warning, except an
  invoice's tax totals (`tax_totals`): its untaxed and total amounts read its stored fields and
  its tax groups are a dataset of its tax lines summed by tax group. A `t-call` inside a table
  is followed (its attributes are names in the called template, as QWeb passes them), the loop
  over an invoice's one subtotal is read once, a name nothing in the template sets reads false
  (`print_with_payments`, with a warning), and a block floated right (`float-end`) takes the
  right half.
- Page headers and footers read a row: the header the first row placed on its page, the footer
  the last one (a field in a page header shows the document the page belongs to). Page footers
  total the detail rows of their page: `SUM([amount])` or a sum element is the page total,
  `RUNNINGSUM([amount], "report")` the amount carried forward, and a chart or cross-tab there
  covers the page's rows; the page header, drawn before its page is laid out, totals none
  (`RUNNINGSUM([amount], "report") - [amount]` there is the amount brought forward), and
  `report.validate` says so.
- CLI and MCP server reaching every command. 462 tests (plus 17 live tests run on demand: 9 PostgreSQL, 8 SQL Server), including 40 golden rendering snapshots; `cargo xtask ci` green.

## Not yet
- No ODBC source yet, so no Advantage (see `ROADMAP.md`); SQL Server only with SQL Server logins.
- Not yet built or tested on Windows, macOS, BSD or wasm.
