# Decisions

## Follow the Crafting Apps' conventions from the first commit

ReportCraft mirrors GridCraft's workspace (layers, `cargo xtask`, lints, `rustfmt.toml`,
`clippy.toml`), its command model and CLI/MCP shape, and craft-anything's contribution rules, so
it can be proposed to the suite (storytold/artcraft#2638) without restructuring. The bundle id and
repository location are left to the maintainers if it is adopted.

## Report header before page header on page one

On the first page the report header prints above the page header, as users of banded report
tools expect; later pages start with the page header.

## Hand-written CSV and JSON-RPC, no CLI argument crate

Kept dependencies to `serde`, `serde_json`, `thiserror`, `log`, as the sibling apps' lower layers
do. Revisit when the CLI grows.

## SQLite through rusqlite, in its own native-only crate (R1.1)

SQLite is read with `rusqlite` and its bundled SQLite build, so every platform gets the same
engine without a system library. The bundled C library does not build for wasm, so the source
lives in its own crate, `reportcraft-sqlite`, placed at L3 because it implements the L2
`DataSource` trait; the engine depends on it only off wasm, and `data.loadSqlite` answers
"unsupported" in the web build. Our crates stay free of `unsafe`; rusqlite's FFI is safe to use
from safe code, as AGENTS.md requires of dependencies.

Read-only is enforced three ways: the file is opened read-only (as a `file:` URI whose `?`, `#`
and `%` are escaped, so a file name cannot add URI parameters), the statement must be a single
one that SQLite reports as read-only, and `ATTACH` is limited to zero databases. `PRAGMA
query_only` is set as well. A progress handler stops the query at its time limit (30 s by default,
1 h at most); rows are capped by `limits::MAX_ROWS`.

Column types come from the declared type (SQLite affinity rules); expressions without one take the
type of the values returned. Blobs are shown as `<binary, N bytes>` until images land (R2.4).

Open: `data.loadSqlite` takes a path, so an MCP agent can open any database file the user's
account can read. Named connections (R1.3) will replace the path, as specification §11 requires.

## Schema discovery is a trait of its own (R1.7)

`SchemaSource` (tables and views with columns, keys and foreign keys, plus a table preview) is
separate from `DataSource`: a CSV file has rows but no schema, and a database has a schema
before any query is written. Each connector implements what it has; PostgreSQL will implement
both. SQLite reads `sqlite_schema` and the table-valued `pragma_table_info` and
`pragma_foreign_key_list` functions, so discovery runs on the same read-only, time-limited
connection as queries. A foreign key that names no target column is resolved to the target's
primary key. Nullability follows SQLite exactly: a primary-key column accepts NULL unless it says
NOT NULL, except a single `INTEGER PRIMARY KEY` (the rowid). Previews only accept a name that
the schema lists, and quote it, so a table name can never inject SQL.

## Diagnostics: `check` collects, `validate` guards (R2.14)

`Report::validate` stays the guard that rendering relies on: it stops at the first structural
problem. `Report::check` collects every finding as a `Diagnostic` (severity, location such as
`detail.elements[2]` or `groups[0].footer`, message), including warnings and, when the data's
columns are known, unknown fields and totals over text. `report.validate` returns them with
counts and whether the data was checked, so an agent can fix a definition before rendering it.
A definition that does not parse is a diagnostic at location `file`, not a command error.

## PostgreSQL: read-only transaction, cursor, text values (R1.2)

The `postgres` crate (pure Rust, synchronous) keeps our crates free of `unsafe` and of a system
libpq. Every query runs in a `READ ONLY` transaction that is rolled back, with `statement_timeout`
and `lock_timeout` set locally. The query must prepare as a single statement (the extended
protocol refuses several), which also gives the column types; it is then read through
`DECLARE … NO SCROLL CURSOR`, which accepts only `SELECT`/`VALUES`, fetched 1,000 rows at a time
up to the row cap, so a large result is never loaded whole. Rows come back in PostgreSQL's text
format and are converted by column type, which covers `numeric` without a decimal dependency;
values that don't fit (`NaN`, `Infinity`) stay text. Dates stay text until R2.1 formats them.

Schema discovery reads `pg_class`, `pg_attribute` and `pg_constraint` and lists only relations
the user may `SELECT` (`has_table_privilege`). Names in `public` are bare, others are
`schema.table`. A foreign key to a table the user cannot read is kept, its target shown only by
number. Previews accept only a listed name, quoted.

The connection string is never written to errors, logs or `Debug` output; a password left out of
it is read from `PGPASSWORD`, as libpq does. Only plain connections are supported for now (no
TLS); that, `.pgpass`, and named connections (R1.3) are follow-ups. The live tests run against a
scratch database named by `REPORTCRAFT_TEST_POSTGRES` and are skipped without it.

The engine has one set of commands per database kind (`data.loadSqlite`, `data.loadPostgres`…)
sharing the describe/preview/limit helpers. When named connections land (R1.3), they should
collapse into kind-independent commands taking a connection name.

## Formats: per element, locales as a typed table (R2.1)

An element may carry a `format` (`number`, `currency`, `percent`, `date`); the report carries a
`locale` tag. Both fields are optional with defaults (`None`, `en`), so files written before them
still read the same and the format version stays 1. Locales are a table of conventions (decimal
and grouping separators, the space before `%` or a trailing currency symbol, the date pattern),
matched by full tag then language; an unknown tag writes as `en` and `report.validate` warns.
French uses a narrow no-break space to group thousands and a no-break space before units.

Values a format doesn't fit are written as they are (text in a number format, a number in a
date format), never dropped or zeroed; `-0.004` at two decimals is `0.00`, not `-0.00`. A count
ignores a currency or date format on its field. Date patterns are `strftime`-style through
chrono and are checked before use (an unknown directive is a validation error, never a panic);
dates are read from ISO 8601, SQL (`2026-10-01 14:05:00+02`) and RFC 3339 text. Day and month
names are English for now (follow-up under R2.1).

The sample's amounts now have two decimals and grouping; the golden snapshots changed only in
those texts (reviewed), and a French reference report was added.

## Typed parameters, resolved once per run (R1.8)

A parameter declares a `type` (text, integer, number, boolean, date, date_range), optional
`choices`, `multiple` and `required`. Older files, with only a name, label and default, read as
text parameters. Supplied values arrive as text (a JSON number or boolean is accepted and
converted; an array gives several values), are parsed by type, compared with the choices as
parsed values (`010` equals `10`), and resolved with the defaults once, before rendering; any
problem stops the render with every message. A multiple parameter's default lists values
separated by `;`. Values for undeclared names still pass through as text, as before, and
`report.validate` warns about them. Resolved values keep their type for the query binding of
R1.5; the report shows their canonical text through the element's format (dates ISO, ranges
`from..to`, lists joined by `, `).

## Report parameters in queries: `:name`, bound (R1.5)

Queries name report parameters as `:name`, a date range as `:name.from` / `:name.to`, and a list
parameter expands in place into one placeholder per value (`IN (:branches)`), the same in every
database. `reportcraft_data::bind` scans the SQL, skipping string literals (including `E'…'`
with backslashes), quoted identifiers, `--` and nested `/* */` comments, dollar-quoted strings
and `::` casts, and writes only placeholders into the text: `?1`… for SQLite (bound natively),
`(($1::text)::bigint)`… for PostgreSQL, where every value travels as text and is cast to the
parameter's type, so the server never has to guess a type and `numeric` stays exact. A name the
report doesn't declare is an error, so a typo never silently becomes NULL; a declared parameter
without a value binds NULL. Parameters are resolved only when the query uses them. Both
connectors check that the number of placeholders matches the number of values. PostgreSQL
accepts bound values in `DECLARE … CURSOR` through the extended protocol, so results are still
read in batches.

## Group pagination and the "fresh page" rule (R2.3)

Groups gain `keep_together`, `repeat_header` and `page_break_before` (optional, default off, so
existing files and snapshots are unchanged). The layout tracks the open groups: a new page prints
the page header, then the headers of the open groups that repeat, outermost first, reading the
group's first row. `keep_together` computes the group's height (header, nested groups or rows,
footer) and moves it to a new page only if it doesn't fit in the room left but does fit on a new
page below the page and repeated headers; a taller group flows from where it is. A page that holds
only page and repeated headers is "fresh": no break is taken there (a break would not give more
room), which rules out blank pages and endless breaks, and `page_break_before` on a group that
already starts a page does nothing. A group's footer that flows to a new page shows the group's
repeated header above it. `report.validate` warns when repeated headers leave no room for a row.

Since the follow-up, the group's height is measured as it will show, row by row, with the
writer that lays it out: a band hidden for its rows (`visible_if`, `hide_when_blank`) takes no
room, and text that grows counts its grown height. Measured at design height, a group whose
footer is blank or whose rows are partly hidden moved to a new page for nothing, and one whose
notes wrap stayed and was cut. It evaluates each row's conditions once more, only for groups
kept together. Labels across are still measured a row at a time, and the widow and orphan
estimates (`min_rows`) still use design heights (on the roadmap).

## Paper, orientation and columns (R2.9)

`PageSetup` gains `paper` (A3, A4, A5, Letter, Legal), `orientation`, `columns` and
`column_gap_mm`, all optional. `width_mm`/`height_mm` stay the source of truth when no paper is
named, so earlier files read the same; landscape puts the long side across whichever way the size
was given. `PageSetup::size()` is the one place that answers "how big is the page".

With several columns, group headers and footers and the detail band go into the current column
(their elements are positioned within the column's width) and flow down, then into the next
column below the page header, repeating the open groups' headers, then onto a new page. Report and
page headers and footers span the page; the report footer is placed below the lowest column. With
one column the layout is unchanged, and the existing snapshots did not move. `report.validate`
checks column bands against the column width.

## Lines and rectangles; colours are a closed format (R2.4)

Two content kinds draw shapes over the element's box: `line` (top-left to bottom-right corner,
so a zero height is a horizontal rule) and `rect` (border and/or fill). Laid-out items carry an
optional `shape` instead of text; the HTML writer draws a page's shapes as one SVG layer under
the text. Colours are accepted only as `#rgb` or `#rrggbb`, checked when the report is validated
and again by the writer, which draws nothing for anything else: a colour string can never carry
markup or CSS into an output. Images are a follow-up (source, size limits, attribution).

## Labels are columns filled across (R2.12)

Labels reuse the columns of R2.9 with `column_order: across`: detail bands fill a row of
columns left to right, the row's height is its tallest label, then the next row starts; a row
that doesn't fit starts a new page. Group headers and footers close a partly filled row and sit
in the first column, so labels of different groups never share a row. Report headers and
footers still span the page. With `down` (the default) or one column, nothing changes.

## Cancellation is a shared flag, dropped when the command ends (R1.9)

`reportcraft_core::Cancel` is an atomic flag shared by its clones, plus an optional deadline
(native only: the web build has no clock). Long work checks it between steps: SQLite through its
progress handler, PostgreSQL through a watcher thread that sends the server a cancel request
(the statement is stopped there, not just abandoned), the layout every 256 rows. A raised flag
gives `Error::Cancelled`; a passed deadline gives `Error::TooLarge` like the existing time
limits. The session lowers the flag when a command ends, so a stop request never outlives the
command it was meant for. The MCP server reads messages on a separate thread so a
`notifications/cancelled` reaches the running request; one for a request not yet started makes
the server skip it without a reply, as the protocol allows. Memory is limited by an estimate of
the rows' size (enum plus text), cheap to keep up to date and close enough to stop a runaway
query long before the process runs out of memory.

## Barcodes: own encoders, module grids in the document (R2.11)

The encoders (`reportcraft-barcode`, L0, no dependencies) are written from the public standards
rather than pulled in: they are small, have no unsafe code or transitive dependencies, and the
model can check a fixed value when a report is validated. An encoder returns a grid of modules;
the layout puts it in the document as a `barcode` shape with its quiet zone, and each writer draws
it at the box's size (HTML: one SVG path in module units on a white ground). Linear codes stretch
to the box width and print their text below; QR codes are square, as large as the box allows.
A value that can't be encoded (a letter in an EAN-13, an emoji in Code 128) is printed as text,
so a wrong label is visible rather than blank. Tests decode the output with zxing-cpp outside the
repository; inside, the encoders are checked against the standards' worked examples and
capacities.

QR codes pick the most compact mode the whole value fits: numeric for digits alone (three to 10
bits), alphanumeric for capitals, digits and ` $%*+-./:` (two to 11 bits), bytes otherwise. A
40-digit order number then takes a version 2 symbol instead of 3, so its modules are wider in the
same box. Mixing modes within one value (an URL with a long run of digits) would save a little
more; it isn't done, as the gain is small and one mode per symbol is easier to check.

## The query cache is opt-in, per load, for the session (R1.10)

A load reuses cached rows only when it says how old they may be (`cacheSeconds`); otherwise it
reads the database, as before. The key is everything that shapes the result: source kind, target
(the file, or `user@host:port/database`), the SQL as sent, the bound values, the row and memory
limits. The cache lives in the session (at most 8 results, 1 GiB), so it helps the designer, the
MCP server and the future control channel, not a one-shot CLI run; a disk cache waits for a
settings location (R1.3). Rows are held in an `Arc`, shared by the cache and the session, which
also stops `Session::execute` from copying the loaded rows before every command. Every load says
when its rows were read (`refreshedAt`, local time), and a report can print it.

## Subreports are laid out apart, then placed block by block (R2.5)

A subreport element holds a whole report definition and the name of a dataset. The session keeps
named datasets beside the report's own rows, loaded by the same commands with `"dataset"`; links
pick the dataset rows matching the current row, through an index built once per element (values
compared as text, so an integer id matches the same id read as text; nulls match nothing). The
subreport is laid out by the same writer on an endless page as wide as its element, without page
header or footer, recording where each band (and each block of a nested subreport) starts. The
parent cuts it at those marks and places the blocks below the band's top, moving to the next
column or page between blocks; a block never splits, and one taller than a page is placed anyway
on a fresh page, as bands are. The band then ends below the subreport, keeping the room it had
under the element. Page numbers stay in the main report (a subreport has no pages of its own),
and nesting is capped at three reports. With no matching rows a subreport is hidden by default,
or shows its headers and footers with zero totals (`hide_when_empty: false`).

## A subreport repeats its report header, not a page header (R2.5)

A list of payments that runs over three pages should show its column titles on each. A group
has `repeat_header`; a subreport gets the same option, with the same name.

- What is repeated is the subreport's **report header**: that is where its column titles are,
  since a subreport has no page header (it is laid out on an endless page, and the main report
  keeps the page header and footer). Using its page header band instead would have changed
  reports that have one today and see it ignored.
- The child's layout says how many of its blocks the report header made; the parent keeps a copy
  of them and places them first on each page or column it moves to while placing the rest. A
  header that itself moves to the next page (kept with its first line) is not printed twice there.
- Off by default and left out of the file when off, so reports read before lay out as they did.
- The designer sets it with the subreport's other options: the dataset, picked among those
  loaded, and the links, each a dataset column equal to a field of the report. A value that isn't
  among the choices (a dataset not loaded yet) stays as it is rather than being cleared. The
  subreport's own bands are still edited in the file.

## PDF goes through craft-pdf; fonts are found, not shipped (R2.6)

The PDF writer is its own crate (L4) over `layout::Document`, like the HTML writer, and uses the
suite's `craft-pdf` (`write`, `write-simple-text`) with the patched Krilla, both pinned to the
craft-libs revision GridCraft uses (Etienne approved the git dependency and the root
`[patch.crates-io]`). Text is shaped with rustybuzz (the version Krilla uses, so one copy) and drawn
as glyph runs: the measured width gives right and centre alignment, and text wider than its box
starts at the left edge and is clipped to the box, as the HTML writer's CSS does. The baseline
follows the CSS line box (line height 1.2, half the leading above the ascender), so the PDF and the
HTML pages match. No font lives in the repository: `REPORTCRAFT_FONT`/`REPORTCRAFT_FONT_BOLD`, then
a craft-fonts checkout (`CRAFT_FONTS_DIR`, Inter), then common system fonts; none found is an error
that says what to set. A character the font lacks becomes `.notdef` and a warning, not a silent
gap. The engine returns the PDF base64-encoded in the command result so the MCP server and the CLI
share one path. CI installs `fonts-liberation` for the writer's tests, which fail on CI (but skip
locally) when no font is found.

## Formulas: an Excel subset, evaluated by our own crate (R2.2)

Formulas use the syntax report authors already know from spreadsheets (decided 2026-11-01):
`IF([qty] > 10, [price] * 0.9, [price])`, fields in brackets, `,` or `;` between arguments. The
parser and evaluator are a crate of their own (`reportcraft-expr`, L0, chrono only) so the model
can check formulas and the layout can run them, on every target including wasm. No existing crate
fit: spreadsheet engines are tied to a cell grid, and general expression crates have other syntax
and no Excel semantics. Formulas can only compute: there is no function that reads a file, the
network or the clock beyond the render's own time, so a shared report never runs code.

Semantics follow Excel where it has an answer, so a formula behaves as its author expects:
operator precedence (negation before `^`), blanks as 0 or `""`, case-insensitive text comparison,
errors as values that flow until `IFERROR`, `ROUND` on the 15 significant digits Excel keeps
(`ROUND(2.675, 2)` is 2.68), numbers shown with 15 digits (`0.1 + 0.2` is `0.3`), `DATE` adding
1900 to years below 1900. Where Excel's answer comes from its cell grid we chose the report's
equivalent: a field given directly to `SUM`, `COUNT`, `AVERAGE`, `MIN`, `MAX`, `COUNTA`, `SUMIF`,
`COUNTIF` or `AVERAGEIF` is a range — that field over the rows the band summarises (the group in a
group band and in the detail band, every row in the report header and footer). Dates are values
of their own rather than serial numbers: a date plus days is a date, a date minus a date is days,
and text holding an ISO date (as data sources write them) is read as a date where one is
expected; `YEAR(45000)` is `#VALUE!`. An empty date stays empty through date functions, so a
missing return date prints nothing rather than 1900.

Named formulas are computed once per row before sorting and grouping, as extra columns, so they
work wherever a field does (groups, sort, totals, subreport links); they are evaluated in
dependency order and a circle is a validation error. They may not summarise rows (that would make
a row's value depend on its group, which depends on the sort); totals go in formula elements.
(Since lifted for totals over a row's group: see "Totals in named formulas" below.)
Aggregates that don't read the current row are remembered for the rows being summarised, so a
share-of-group in the detail band costs one sum per group, not one per row. Hostile input is
bounded: formulas are at most 8 KiB and 100 levels deep (checked while parsing, so evaluation
recursion is bounded too), 255 arguments, 256 named formulas, 32 KiB of text per result.

## Office export: lines of text, typed cells, tab stops (R2.7)

Both writers read the laid-out `Document`, as the HTML and PDF writers do, so an export shows
what the report shows. Items whose tops line up (within 0.25 mm) form a line. The layout now
keeps, next to an item's text, the typed value behind it and its format (`Item::cell`), and the
document records its margin, so a writer can keep a number a number.

A spreadsheet is for working on the figures, not for looking at pages: XLSX is written from a
continuous layout (`render_continuous`: one endless page as wide as the body, page header once,
no page footer or page breaks, one column), a row per line and a column per distinct left edge,
column widths from the gaps between edges. Numbers, booleans and dates are typed cells with the
element format turned into an Excel code (`#,##0.00 "€"`, `0.0%`, a `strftime` pattern as
`dd/mm/yyyy`); a pattern Excel can't express is written as text. Excel shows the codes with the
reader's own separators.

A Word document is for sending or editing a page: DOCX keeps the pages and margins. Absolute
frames would be faithful but awkward to edit, so each line is a paragraph with an exact height
that puts its text where the layout did (the text sits at the bottom of the line, so the
paragraph ends one text line below the items' top), and each item sits on a tab stop at its
position: left, right or centred as it is aligned. Rendered by WordCraft, the sample matches the
PDF to a couple of pixels. The bottom margin keeps 3 mm of slack so rounding never pushes a
footer onto a page of its own. Both files carry a fixed creation date, so the same report gives
the same bytes. Lines, boxes and barcodes are left out with a warning for now. The office crate
is a native-only dependency of the engine, like the database sources.

## Conditions are formulas on bands and elements (R2.10)

A band or element shows on a formula (`visible_if`) and a band can start a new page on one
(`page_break_before_if`), read like a formula element in the same band (current row, the rows it
summarises, parameters). There is no separate condition language: one formula engine, one set of
diagnostics. A condition holds for TRUE or a non-zero number; FALSE, 0 and a blank don't. An
error never hides anything or breaks a page, so a mistake in a condition shows up as data on the
page rather than as data silently missing.

Hiding is about printing, not about data: a hidden detail row still counts in its group's totals
(filtering rows belongs in the query or, later, a report filter). A hidden band takes no room; a
hidden element keeps its room, so the band's other elements don't move. Page footers keep their
room when hidden so the body ends at the same height on every page; a hidden page header frees its
room. `keep_together` still estimates a group's height from every band, so a group with hidden
bands may move to a new page a little early (noted in the roadmap).

## Printing goes through craft-print, and only on confirmation (R2.8)

Printing reuses the suite's spooler crate (`craft-print`, same craft-libs revision as
`craft-pdf`): the report is rendered to PDF exactly as an export, then handed to CUPS (`lp`) or
the Windows print API, with copies, collation, duplex, grayscale and scaling as job options.
Page ranges (`1-3,5`, `8-`) pick pages of the laid-out document, so a printed page carries the
same "page N / M" as in the full report.

A print job leaves the application and uses paper, so `file.print` only sends it with
`"confirm": true`; without it, the command renders the document and answers with the job it
would send (printer, pages, copies, the `lp` command line). That keeps three promises at once:
programmatic calls never open dialogs, the empty-parameters crash test never prints, and an MCP
agent proposes a print that a person confirms (§11, §18.3). The CLI's `print` confirms unless
`--dry-run` is given, because the person typed it. Copies are capped at 99. The printer list and
job come from the system, so printing is native-only; the browser build answers that it isn't
available.

## Saved connections: definitions in settings, passwords in the keychain (R1.3)

A connection is saved by name with what it takes to reach the database, nothing more: a SQLite
file, or a PostgreSQL host, port, user and database. Definitions live in the suite's settings
file through `craft-settings` (the folder the suite's rules choose, `REPORTCRAFT_CONFIG_DIR` to
override), so they are hand-editable TOML that survives updates. Passwords go to the system
keychain through `keyring` (MIT/Apache-2.0, crates.io; craft-libs has no keychain crate yet). Its
default backends are pure Rust (Secret Service over zbus, the macOS Keychain, the Windows
Credential Manager), so CI needs no system library. The keychain sits behind a small
`SecretStore` trait so tests use memory and never touch a user's keychain. The PostgreSQL
connection string is built only to hand to the driver; results, errors and the query log show
`user@host:port/database`.

The CLI reads a password from stdin (`--password-stdin`), never from its arguments, which end up
in shell history and process lists. Saving and deleting change the user's settings and keychain,
so, like printing, they do nothing without `"confirm": true` and otherwise say what they would do:
an MCP agent can propose a connection that a person confirms. Letting an MCP session use *only*
saved connections (no raw paths or connection strings) is the next step for §11 and is listed in
the roadmap. The connections crate is native-only (L3); the browser build lists none.

## An MCP client is an agent: saved connections only, no confirmed actions (§11)

Every command declares what it touches (`Access`: reads, edits the session, or acts outside the
application), and the MCP tool list turns that into MCP annotations, so a client can tell a
preview from a print. The session carries a `Policy`. A person (CLI, the future app) may do
everything; the MCP server narrows the session to `Policy::AGENT` for as long as it serves:
databases only through saved connections (a raw file path or connection string is refused with
a message that says how to save one), and external actions (`file.print`,
`data.saveConnection`, `data.deleteConnection`) can be called without `confirm`, which answers
what would happen, but `"confirm": true` is refused. That is the propose → approve flow of §18.3
without a dialog in the engine: the agent proposes, a person confirms in the app or at the
command line. Whoever starts the server can widen it (`mcp --allow-paths --allow-actions`), a
choice made by a person rather than by the agent. Inline data (`data.loadCsv` with the CSV text,
`report.load` with JSON) stays allowed: it reaches nothing the agent didn't already have.

## Day and month names come from chrono's locale data (R2.1)

`%A`, `%B`, `%a`, `%b` and `%p` follow the report's language through chrono's `unstable-locales`
feature (the `pure-rust-locales` tables, pure Rust and wasm-safe) rather than names of our own:
one source of truth, maintained upstream, already used by the date code. Each entry of the
locale table names its chrono locale (`fr` → `fr_FR`, `de-CH` → `de_CH`); an unknown locale
writes English, as it writes `en` numbers. The names are what the locale data says, lower-case
in French or Italian, for instance. Excel exports keep their own codes (`dddd`, `mmmm`), which
Excel shows in the reader's language.

## Formulas write text in the report's language; format codes stay English (R2.2)

When a formula turns a number into text (`&`, `CONCAT`, `LEFT`…), it uses the report's decimal
separator, as Excel's General format does in a French workbook; `VALUE` reads either separator.
`TEXT(value, code)` takes an Excel format code. Codes are written as in English Excel (`.` for
decimals, `,` for thousands) whatever the report's language, so a report is portable and the
code means the same everywhere; the result uses the locale's separators and day and month names.
The evaluator gets these from the caller (`Env::locale`), like everything else it reads, so the
expression crate stays free of the report model. A code it doesn't support gives `#VALUE!`
rather than a guess.

## Colours are style values; conditional colours are formulas that return one (R2.4)

A text element's style can carry a colour and a background (`#rgb` or `#rrggbb`, saved as
`#rrggbb`), held as a small `Color` value so the style stays a plain copyable value and every
writer gets validated bytes, never a string it would have to trust. A conditional colour is not a
new rule language: `color_formula` and `background_formula` are formulas whose result, when it is
a colour, replaces the style's for that row (`IF([amount] < 0, "#c00", "")`), so one formula
engine covers visibility, page breaks and colours. Anything else (blank, text, an error) keeps
the style's colour. HTML writes CSS, PDF fills the glyphs and a rectangle behind the box, DOCX
sets the run's colour and shading, XLSX the cell's font and fill. Golden snapshots print colours
only when set, so reports without them keep their snapshots.

## Conditional bold is a condition, not a style formula (R2.10)

Bold for the rows that matter (a large amount, an overdue date) follows the conditional colours,
but a weight has two values, so `bold_if` is a condition like `visible_if` rather than a formula
returning a style.

- TRUE (or a non-zero number) makes the text bold, FALSE, 0 or a blank plain, whatever the style
  says: a bold column can be made plain on some rows too. Text or an error keeps the style's
  weight, as a colour formula keeps the colour.
- It is part of the element's style for the row (`style_of`), which the layout also uses to
  measure grown text: bold text is wider, so a `can_grow` box may wrap on the bold rows only.
- Every writer already draws `style.bold` per item, so nothing changed in them.
- A conditional number format waits: it would need a format per row in the XLSX column and in the
  designer a list of formats; on the roadmap.

## A band kept with the next one asks for the room of what follows (R2.3)

`keep_with_next` on a band means it is never printed alone at the bottom of a page or column.
On a group header, "what follows" is known without laying anything out twice: the headers of
the inner groups and one detail row. Before placing the header, the layout asks for that much
room below it; when it isn't there, the header moves to the next column or page. A fresh page
never moves on, so a header whose followers can't fit anywhere is still placed rather than
looping. It is opt-in so existing reports keep their pages; the designer can turn it on by
default for new group headers.

## DOCX draws shapes as pictures anchored behind the text (R2.7)

Word has no "rectangle at this exact place behind the text" that docx-rs can write, but it can
anchor a picture to the page. Backgrounds, line segments, box fills and borders are 1 × 1 PNGs of
their colour stretched to their box; barcodes are black-and-white PNGs of the module grid with
their quiet zone, several pixels per module so a viewer's smoothing never blurs a module (the
EAN-13 and QR code of the test report decode with zxing-cpp from WordCraft's rendering). The PNGs
are written by a small encoder of our own (stored deflate blocks, CRC-32 and Adler-32), so no
image crate comes in. docx-rs writes every anchor in front of the text with square wrapping and
the same drawing id; the writer adjusts the built XML before packing it (behind the text, no
wrapping, one id per drawing) and names the pictures itself, so the same report still gives the
same bytes. Diagonal lines are not drawn yet.

## The designer starts small, on the suite's egui fork, and only runs commands (R3.1)

The designer is `reportcraft-ui-egui` (L6) and the `reportcraft` app (L7), on egui and eframe 0.37
from the suite's fork at the revisions craft-libs pins (root `[patch.crates-io]`, as GridCraft
does), rendering through wgpu. The first version is deliberately small so the engine can be
tried by hand: a banded canvas drawn to scale from the report model, a live preview drawn from the
same `Document` the writers read, menus for files, data and exports, and a read-only properties
panel. Every action is an engine command (`Session::execute`), so the designer can't do anything
the CLI and MCP can't, and the preview renders again only after a command that edits the
session (`Access::Edit`). File dialogs are behind a `Dialogs` trait: the app answers with rfd, tests
with fixed paths, so the designer is tested headless by running egui frames without a window.
craft-ui's controls and craft-menu come next, with editing (R3.2); starting with plain egui kept
this first step independent of craft-libs' UI revision, which is newer in GridCraft than ours.
`--screenshot` lets agents and CI look at the window without a screen grabber.

## Designer edits are engine commands, applied when an edit is finished (R3.2)

Editing a report adds five commands, so the CLI and MCP agents can do what the designer does:
`report.addElement`, `report.setElement` (with `move_to` another band), `report.removeElement`,
`report.setBand` and `report.setProperties`. Bands are named as diagnostics name them (`detail`,
`groups[0].header`). Each command edits a copy of the report and keeps it only if it still
validates, so a refused edit (an element past the page, a formula that doesn't parse) leaves the
report as it was and the status line says why. The canvas doesn't edit anything itself: it reports
events (select, move, resize, drop) that the designer turns into commands. A drag is measured
from where the button was pressed, so the element follows the pointer, and lands on a 0.5 mm
grid. The properties panel edits a working copy and sends one command when an edit is finished
(focus left, a drag stopped, a choice made), not one per frame, so the preview renders once per
edit. Undo (R3.4) will record these commands.

## Undo keeps whole report definitions, recorded by the engine (R3.4)

Undo lives in the session, not in the designer: after any command that succeeded and left the
report different, the engine keeps the report as it was (at most 100, the oldest dropped), and
`edit.undo` / `edit.redo` swap it back. A report definition is small (a few kilobytes even with
subreports), so whole copies are simpler and safer than inverse operations, and every way of
changing the report (designer, CLI `run`, MCP) is undoable alike, including `report.load`. Data
loads, read-only commands and refused edits don't touch the history, and a new edit clears what
was undone. Text boxes keep their own undo while they have the keyboard.

## The control channel drives the open window as an agent would (R3.3)

`reportcraft --control PORT` listens on 127.0.0.1 only, for JSON lines, as GridCraft's does. A
connection must first give a token the app writes, at start, to a file only its user can read
(`$XDG_RUNTIME_DIR/reportcraft-control-PORT.token`, removed on exit), so another account on the
machine, or a web page aiming at localhost, can't drive the window. Requests are engine command
ids plus `ui.state`, `ui.screenshot` and `app.quit`; the window answers them between two frames,
so a request sees exactly what the person sees and the canvas and preview follow. Commands run
under the agent policy (saved connections only, no confirmed external action): whoever holds the
token is a program, not the person at the screen. The server is plain std (a thread per
connection, at most eight, lines up to 16 MiB, a reply within ten minutes); the network code is in
the app (L7), the token helpers in the engine so `reportcraft-cli send` shares them.

## The designer speaks the suite's languages through craft-i18n (R3.5)

Interface text goes through craft-libs' craft-i18n, wired as its recipe says: the catalogs are an
optional build input (`CRAFT_I18N_DIR`, a checkout of storytold/craft-i18n), embedded by the
designer's `build.rs` with `include_str!`; without it the interface is English, and
`CRAFT_I18N_REQUIRED=1` makes a missing checkout an error for releases. Every visible string is
English source text in `tl!` (or `tf!` with `{placeholders}`), so shared words (File, Undo, Paper…)
come translated from craft-i18n's common catalog. ReportCraft's own strings have no catalog in
craft-i18n yet, so they live in this repository (`i18n/fr.tsv`, craft-i18n's format and clean-room
rule) until they are synced there; the build takes craft-i18n's `reportcraft.tsv` when it exists,
else ours, and only offers a language that has one. The language is the system's, or `--lang`, or
View ▸ Language; offered languages are left-to-right ones for now. Engine messages stay English.

## Charts are laid out as shapes and text, not by a chart library (R5.1)

A chart element totals a field by category over the rows its band summarises, as formulas and
totals do, and the layout draws it with the primitives every writer already has: rectangles for
bars and markers, segments for lines and axes, text for titles, values and legends, plus one new
primitive, a filled polygon, for pie wedges (arcs in steps of at most 5 degrees). So HTML (SVG),
PDF (paths), DOCX (pictures anchored behind the text; the wedge is a transparent PNG) and the
designer's preview (one mesh per wedge, so no seams) draw charts without knowing what a chart is,
and golden snapshots check their geometry. Categories keep the order they first appear in (the
report's sort), at most 60. Colours come from a fixed palette of eight with contrast on white.
Several series, axes with ticks and native Excel charts are next steps.

## KPI tiles (R5.1)

The card of every dashboard tool: one number, read at a glance. First piece of the dashboards
Etienne asked to move on to on 2026-12-05, ahead of filters and an interactive dashboard page.

- An element like a chart (`"kind": "kpi"`): a field totalled over the rows its band summarises,
  so the same tile is a report's grand total in the report header, a branch's in its group
  footer, and a dashboard's card. Drawn with the primitives every writer has (a frame, three
  texts), so HTML, PDF, DOCX and the preview show it with no change.
- The total is as large as the tile allows (its height left by the caption and the target line,
  and 90 % of its width, as Word and browsers draw a slightly wider face than the layout's
  metrics), at most 60 pt: a tile resized in the designer keeps its number filling it. It sits
  right under the caption rather than centred, so the totals of tiles side by side share a top:
  DOCX writes text as one paragraph per line of items with the same top, and centred totals of
  different sizes became paragraphs stacked down the page.
  Without a format it is grouped with 0 or 2 decimals (`6 084` rather than `6084.25`); the
  element's format wins when it has one, the target written in it too.
- A target is a number for now. At or above it the total is green, below it red; `lower_is_better`
  turns that round (costs, delays, returns late). The line below says the share reached, after
  the word "Target" in the report's language (a new word of each locale, as yes/no). A target read
  from a field, a formula or a parameter, and a trend over a previous period, are next steps: they
  need the tile to evaluate a formula over its rows, which named formulas don't do yet.
- The caption is the label, else the field's name: the layout has no translation catalogue. The
  designer inserts a tile on the first numeric column (a chart too: a sum of a text field shows
  nothing), or counts rows when there is none.
- A colour is decided by the target, not by `color_formula`, which stays for texts; the tile's
  `background` fills it.

## Database connections stay pure Rust; PostgreSQL is encrypted with rustls (R1.2, R1.4)

Etienne decided on 2026-11-11: connections in pure Rust for now. So no ODBC yet (it needs the
system's driver manager and each vendor's C driver; Advantage has no other route, so it waits),
SQL Server will come through a Rust driver (tiberius), and TLS goes through rustls with the ring
provider (no system library; ring compiles a little C and assembly with the project, as the
bundled SQLite does). PostgreSQL follows libpq's `sslmode`, so connection strings mean what
people expect: `prefer` (the default) and `require` encrypt without checking the certificate, as
libpq does; `verify-full` (and `verify-ca`, held to the same standard) checks it against the
system's certificate authorities (`rustls-native-certs`, which honours `SSL_CERT_FILE`) and the
server's name; `disable` sends nothing encrypted. The driver only knows `disable`, `prefer` and
`require`, so the strict modes are turned into `require` plus verification before parsing. A
failed handshake says which check failed and what each mode does. Saved connections keep an
`sslmode`; the designer offers it as a plain choice.

## SQL Server through tiberius, read-only by three locks (R1.4)

Following the pure-Rust decision above, SQL Server is read with tiberius (TDS 7.3, rustls, MIT or
Apache-2.0), not ODBC. Its API is async; the source runs its own single-threaded tokio runtime for
each call, so it stays synchronous like the other sources and the engine knows nothing of async.
The connection string is ADO.NET's, the form SQL Server people already have; a password left out of
it may come from `SQLCMDPASSWORD`, as `sqlcmd` does, so it needn't be on a command line. Saved
connections use the same `sslmode` words as PostgreSQL: `disable` sends only the login encrypted
(SQL Server always encrypts it), `prefer` and `require` encrypt without checking the certificate
(`TrustServerCertificate=true`, as most servers have a self-signed one), `verify-full` checks it.

SQL Server has no read-only transaction, so read-only rests on three locks: the query text is
scanned first (one statement, starting with `SELECT` or `WITH`, comments, strings and `[names]`
skipped, none of the words that write, run code, change the session or end the transaction), it
then runs inside a transaction that is always rolled back (with `XACT_ABORT` and a lock wait limit),
and the documentation asks for a login with only `db_datareader`, the real guarantee. The scan
refuses some harmless queries (a column named `Insert` must be written `[Insert]`); that is the
price of refusing before connecting. Parameters are bound as `@P1`, `@P2`… (`:name` in the
report's query, as elsewhere), each with its own type. The time limit and Stop send a TDS
attention, which stops the statement on the server. Values follow the column types; dates and
times come as ISO text, as PostgreSQL's and SQLite's do, so formats and formulas treat them alike.
In the CLI, the database options became one table of kinds (`--sqlite`, `--postgres`,
`--sqlserver`, `--connection`), so a new database adds a row, not a branch in every match.

## A report names its connection, never where it points (R1.3)

A report's `data` holds the name of a saved connection and the queries run on it, nothing else:
the host, file, user and password stay in each computer's settings and keychain, so a report can
be shared without its credentials (specification §12) and each person runs it through their own
connection saved under the same name, with their own database rights. A name that isn't saved
here is a warning in `report.validate`, and loading says how to save it, rather than an error when
the file is opened. Subreport datasets get their queries in the main report's `data.datasets`, on
the same connection, so one name covers the whole report; a subreport's own `data` is ignored with
a warning. Loading is all or nothing: if a dataset query fails, the rows already loaded stay as
they were. Options such as the time limit stay with the run (CLI flags, command parameters), not
the report, for now. The CLI loads a report's data only when no data option was given, so
`--data` and `--query` keep overriding it, and `validate` reports a failed load instead of
stopping. The field is optional, so older files read unchanged and `format_version` stays 1.

## Pictures in reports (R2.4)

An image element holds a PNG or JPEG picture, embedded in the report file as base64 or read from
a field of the current row. Only these two formats, because every writer takes them without a
conversion we would have to trust: Krilla embeds JPEG data as is and decodes PNG, rust_xlsxwriter
and the browser read both, and docx-rs writes PNG (so a JPEG is decoded and written again as PNG
for DOCX). A picture is recognised by its first bytes and its size read from its header in
`reportcraft-core` (no decoding, no dependency, wasm-safe), so the layout can keep its proportions
(`fit: contain`, the default, centred) or stretch it (`fit: stretch`) without decoding anything.
Limits: 16 MB and 50 million pixels a picture, checked before any pixel is allocated.

Decoding lives in `reportcraft_layout::pixels`, with the decoders Krilla already uses (`png`,
`zune-jpeg`), so there is one copy of each. Writers that need pixels use it (DOCX for JPEG, the
designer's textures, sampled down to 1,024 pixels a side), and the PDF writer decodes each distinct
picture once before handing it to Krilla: Krilla decodes PNGs while it writes the file, and one
damaged picture would fail the whole export. A picture damaged past its header is left out with a
warning instead. In the layout a picture's bytes sit behind an `Arc`, so a logo in the page header
is one copy however many pages show it, and the PDF writes it once (Krilla also deduplicates by
content; docx-rs does the same for identical media).

A field gives a picture as text: base64, or a `data:image/…;base64,` URI. That is what Odoo's API
and CSV exports give, and it keeps `Value` without a bytes variant (one more arm in every match over
values, for one use). Database blobs that hold a PNG or JPEG (SQLite `BLOB`, PostgreSQL `bytea`,
SQL Server `varbinary`) now come from those sources as `data:` URIs; other blobs keep their former
text (`<binary, N bytes>`, `0x…`). Pictures from a path in a field are left for later: the engine
reads no file itself today, and a path would need the same allowed-paths rules as data files.
The designer embeds a picture through its file dialog; agents and scripts pass base64 to
`report.addElement` or `report.setElement`, so no new command reads files.

## Picture files: a folder per connection, read by the engine (R2.4)

Odoo keeps pictures out of the database: `ir_attachment` holds a relative path (`store_fname`,
such as `3f/3f5a…`) into the database's filestore on the server's disk. A field that names a
picture by a path is read relative to a *picture folder*, never as an absolute path, so a report
stays portable and a shared report can't read arbitrary files. The folder belongs to the saved
connection (each computer says where that database's filestore is, as it says where the database
is) and applies to rows read through it; it can also be set for the session from the CLI or the
engine (`data.setPictureFolder`), which an MCP agent limited to saved connections may not do.
Only files inside the folder are read: the path must be relative with plain components, and the
file is resolved with its links before the check, so a link can't lead out. Each file is capped
like any picture, and a render reads at most 512 MB of distinct files (repeats come from a cache).

The layout reads no file: it asks a `PictureFiles` the caller gives it (`render_with_files`) for
values that aren't base64 or a `data:` URI, and the engine passes one over the folder. So the
layout stays wasm-safe and testable, and other sources of files (a URL, an Odoo API) can come
later behind the same seam.

Odoo 20 stores its product pictures as WebP, so WebP joined PNG and JPEG: Krilla embeds it
(decoded, as it does PNG), and `image-webp`, already in the lock file through Krilla, decodes it
for DOCX and the designer. In the demo database every `image_128` … `image_1920` attachment points
to the same full-size file, so a catalogue of 14 products made a 4.9 MB PDF. Pictures more than
twice as large as their box needs at 300 dpi are therefore sampled down (each pixel the average of
those it covers) and embedded as PNG in PDF and DOCX: that catalogue is 0.6 MB, with no visible
loss. Smaller pictures keep their bytes (a JPEG stays a JPEG).


## Pictures in XLSX: anchored on the row they stand beside (R2.4, R2.7)

A spreadsheet has no page to place a picture on: `rust_xlsxwriter` anchors an image to a cell, with
an offset inside it. Each image or barcode is anchored on the sheet row of the first line of text
on its page that starts within the picture's height (a product photo beside its name), or on a row
of its own when no text stands beside it. The column is the one starting at the picture's left
edge (picture edges count when columns are made, so a picture never sits on a text cell's left).
The row grows to hold the picture, and the text on it is centred vertically, as it reads beside a
logo or a photo. Rows stay one per line of text: making a picture span several rows would change
every report's sheet for the sake of a few, and break the "a row per line" reading of the export.

Images and barcodes share the code DOCX already used (`pictures.rs`): pictures are converted to PNG
and sampled down to their print size once, barcodes drawn black and white with their quiet zone.
Lines, boxes and charts are still left out of XLSX with a warning; cell borders could stand in for
lines and boxes later.

## Odoo QWeb templates: imported and previewed, not written back (R4.1)

Scope decided with the maintainer on 2026-11-14: a QWeb report template is *read* into a
ReportCraft report and previewed on sample rows; ReportCraft doesn't write QWeb back. Writing back
would mean keeping Odoo's HTML, Bootstrap classes and Python expressions intact through every edit,
which a banded model can't hold; the value is in moving a report over, then editing it here.

Only the format is used, as Odoo's documentation describes it (`t-foreach`, `t-as`, `t-if`,
`t-field`, `t-call`…); no Odoo code is read into the converter or copied (Odoo is LGPL). The tests
use templates written for them. Real templates were tried as local input only, never committed.

How the template maps to the model:
- **Data.** A converted report reads one row per line of each document, columns named as the
  template writes them (`o.partner_id.name`, `line.quantity`), the document's columns repeated on
  its lines, `o.id` telling documents apart. Keeping the template's names makes each column
  traceable to the template and lets SQL alias to it (`AS "o.name"`); the formula language already
  reads dotted names (`[o.amount_total]`).
- **Bands.** `t-foreach="docs"` becomes a group on `o.id` with a page break. The first loop in a
  document's table (whatever it loops over: `o.invoice_line_ids`, `lines_to_report`, a
  `t-set` name) is the detail band, since the report's data gives the lines; each of its rows is a
  part of the detail band, under its conditions. What comes before goes in the group header, what
  follows in the group footer. Other loops are shown once, with a warning.
- **Layout.** HTML is a flow; the model is positioned. Blocks (`p`, `div`, headings) are lines
  stacked down the band; their inline text and fields are placed left to right with widths
  estimated from the characters (a field last on its line takes the rest of it). A right-aligned
  or centred line with several pieces becomes one formula (`"Total: " & TEXT([o.amount_total],
  "#,##0.00")`) so the alignment holds. Tables get equal columns from the header row (a
  `colspan="99"` row doesn't widen the table). It is a starting point to edit, not a pixel copy.
- **Expressions.** Python isn't evaluated. Field paths, Odoo's formatting helpers around one field,
  dictionary keys (`line['label']`), truth tests, comparisons with a literal and `and`/`or` chains
  convert; a `t-elif`/`t-else` shows when the branches before it don't. Names that aren't a loop's
  variable (`company`, `is_pro_forma`) aren't fields. The rest is listed with its template line and
  shown in place as `{expression}`, so nothing disappears silently.
- **Sample data.** Types are guessed from names (`*_id` text, `quantity`/`price`/`amount` numbers,
  `id` integers), amounts get two decimals, pictures are blank.

The converter is its own crate at L2 (`reportcraft-qweb`, on `roxmltree`, already in the lock file
through the PDF stack): it needs only the model, stays wasm-safe, and caps its input (4 MB,
200,000 nodes, no DTD, nesting 64 deep, `t-call` chains 8 deep, 512 elements per band).

## Page bands read the page's row; Odoo's page layouts become them (R4.1)

Page headers and footers used to have no current row, only parameters. They now read one: the
header the row its page starts with (the row being placed when the page broke, or the group's row
when a group footer moved to the new page), the footer the last row drawn on its page. That is
what banded report users expect from a field placed in a page band, and it is what lets a page
header carry a letterhead per document when each document starts a page. Page bands still
summarise no rows: a page total needs the rows of the page, a later change (roadmap). Existing
reports change only where a page band held a field, which used to print blank.

`web.external_layout` and `web.internal_layout` are wrappers from Odoo's report module, never in
the file being imported. Their documented content (the company's logo, name and address above,
its contacts and page numbers below; for the internal one a line with the date, company and page
numbers) is rebuilt in a layout of our own, not copied from Odoo's templates. The company is read
through the document (`o.company_id.name`…), so a report over documents of several companies
shows each its own, and the columns are added to the sample data like any other. Page numbers
count the whole report, not each document, and the company's layout choices (boxed, colours,
tagline, footer text) aren't followed yet: both are on the roadmap.

## Nested QWeb loops become linked subreports; what lies below a subreport follows it (R4.1)

A QWeb template reads records through records (an invoice's payments, a delivery's lines and each
line's serial numbers); the banded model reads rows. The first loop over a document's records
stays the detail band (R4.1). Another loop over a path of the document or of the line becomes a
subreport over a dataset of its own, named after the path (`o.payment_ids` → `o_payment_ids`),
with the same naming of columns (`pay.amount`), the document's (and line's) columns it reads
repeated on each row, and links on `o.id` (and the line's `id`) so a query can return all the
items at once. A subreport rather than an inner group: the items are other records than the
lines, with their own count, and a group can't hold rows that aren't lines. Its sample rows (two
per document or line, the same ids as the main rows) come with the import, so the preview works
at once. Only one loop per band becomes a subreport, as the model allows one per band, and only
one level deep; the rest is shown once with a warning. A condition every element of a nested row
shares is set on its band, so a hidden row takes no room.

Bands used to draw every element at its place and let a subreport flow over what lay below it.
Now the elements whose top is below the subreport's bottom are drawn after it, at the same
distance under its end (never higher than the band put them), on the next page when they don't
fit: a total under a list of payments stays under it. Elements beside the subreport keep their
place. No golden snapshot had an element below a subreport, so none changed.


## Odoo's title lines group the lines by section (R4.1)

Odoo keeps section and subsection titles (and notes) as lines of the document, with
`display_type` saying which; its templates test it on each line and print the section's total
on the title's row, computed in Python. The banded model has a better word for "a title over the
lines that follow, with their total": a group. When the detail band has content shown on a title
line and hidden on a product's (decided by a small three-valued reading of the conditions: the
line's type alone settles `AND(…, [line.display_type] = "product")`, not `[line.amount] > 0`), the
converter adds a group per section, and per subsection inside it. Its header is a copy of what the
detail shows on a title line, in bold as Odoo prints titles, shown when the group starts with a
title; the detail hides title lines, which would otherwise print twice.

Grouping needs a key that sorts in document order, which a line's own fields don't give (section
ids follow creation, not position). So the data carries `line.section_number` (0 before the first
section, then 1, 2… in the order of the lines, the title included) and `line.subsection_number`
(the same within a section) — a window count in SQL over the move's lines. The layout sorts by
group keys and keeps the query's order inside them, so the lines stay in sequence.

The section's total is Python (`section_subtotal`, `_get_section_totals(…)`): an unconverted
expression, or the `t-set` name of one, that speaks of a section's total becomes
`SUM([line.price_subtotal])`, which a group header computes over its group's rows; a warning says
so, since a company whose prices include taxes prints `price_total` there.

Converting Odoo 20's invoice also needed: `t-set` names for conditions (`is_section`), `in (…)`
and parentheses, flags (`collapse_prices`, `is_…`) read by their value and not by being blank,
conditions on the `t` elements around cells (alternatives of a `t-if`/`t-elif` chain start at
the same column), the PDF branch of `t-attf-class` (Odoo hides screen-only cells with
`… if report_type == 'html' else 'd-none'`), a computed `colspan` filling the row, and two spans
of a cell under different conditions laid over each other rather than joined. Sample rows take,
for a field compared with a text, that text, so the preview opens the branch the template
expects (`o.document_tax_mode == 'tax_excluded'`).

## A line's records joined into a text read one column (R4.1)

Templates show a line's taxes, lots or tags as one text: `', '.join(line.tax_ids.mapped('name'))`
or a generator over the records. Repeating them as a subreport would draw a list where the
template draws a phrase. The converter reads such an expression (directly, or through the `t-set`
that names it) as one text column named after the records and the field
(`line.tax_ids.tax_label`), consistent with the other columns, and notes the separator so the
query can fill it (`string_agg(t.name, ', ')` in a subquery, aliased to that name). The column is
text even when its name speaks of taxes or amounts. A filter after `if` is dropped: in Odoo's
templates it leaves out blanks, which `string_agg` leaves out too; other filters, and values that
aren't a plain field (`str(t.amount)`), aren't read yet.

## Groups that number their own pages (R4.1)

Odoo renders each document of a batch on its own and joins the PDFs, so an invoice of two pages
prints "1 / 2" and "2 / 2" whatever comes before it. A banded report lays every document out in
one run, so "page N / M" counted the whole run. A group now says it numbers its own pages
(`restart_page_numbers`, off by default, so existing reports don't change): the page a group
starts on is its page 1, and M is the number of pages up to the next group that starts the count
again. With `page_break_before` (as the documents of an imported template have) no page is
shared; without it, a page two groups share counts for the one that starts on it — the page footer
there already reads the new group's row. Crystal-style "reset page number after group" with a
separate "total pages of the group" was considered: one flag covers both, since a per-group
number with a whole-report total reads wrong. Imported QWeb templates set it on the document
group, as Odoo prints them.

## Calculations on fields become formulas (R4.1)

Templates compute in Python where a banded report computes in formulas: `line.price_unit * 1.2`,
`o.amount_total - o.amount_residual`, `move.quantity != move.product_uom_qty`. The converter
reads the part of Python that means the same in the formula language — fields of the documents
and lines, numbers, `+ - * / **`, parentheses, `round`, `abs`, `min`, `max`, and at most one
comparison (a chained `a < b < c` means something else in a formula) — token by token, and
checks the result parses as a formula before using it. What would change meaning is refused and
shown as written, as before: `%` (modulo in Python, percent in a formula), `//`, text joined with
`+` (a formula joins with `&`), method calls. A calculation reading an amount gets two decimals,
like the amount fields themselves; a field whose root isn't a loop's variable (`company.rate`)
still isn't a column.

## The queries of an imported template come from the database's description of its fields (R4.1)

An imported template reads columns named as it writes them (`o.partner_id.name`,
`line.tax_ids.tax_label`); filling them from Odoo by hand meant writing a join per segment and
knowing which fields are stored, related, translated or many2many. The import now writes those
queries when it is given a saved PostgreSQL connection to the Odoo database
(`file.importQweb` with `connection`, `import-qweb --connection`).

What a field is comes from `ir_model_fields`, the database's own description of its models, never
from Odoo's code (LGPL) or a list kept here: its type, relation, inverse field, relation table,
whether it is stored, the field it relates to, whether it is translated. Reading it is the
engine's work, read-only and model by model: the converter (L2, no I/O) proposes the queries over
what it has been given and lists the models it still needs; the engine reads them and asks again,
each round following the paths one join further (at most 12 rounds and 64 models). The converter
stays testable with a description written by hand, and the description columns whose type changed
between Odoo versions (`translate`, `company_dependent`) are read through `to_jsonb` so the same
query works on Odoo 16 to 20.

How the paths become SQL:
- A many2one field is a `LEFT JOIN` on its model's table, once per field; a record shown alone
  (`t-field="o.partner_id"`) shows its `name`. A related field that isn't stored follows its path
  (`product_id.name` → `product_tmpl_id.name`). A translated field reads the language
  (`coalesce(name ->> 'fr_FR', name ->> 'en_US')`). Pictures are attachments: the query reads the
  attachment's file (`store_fname`), which the connection's picture folder resolves (R2.4).
- Records joined into a text are a subquery with `string_agg` over the one2many or the relation
  table of the many2many, in the records' sequence; the separator is the template's.
- The lines are the document's one2many, in their sequence then id. When the template loops over
  Python (`lines_to_report`), the field is given (`lines`) or, for the few documents whose line
  field is documented (an invoice's `invoice_line_ids`, an order's `order_line`…), taken with a
  warning. An invoice's line field shows only some of the move's lines, by a domain the database
  doesn't describe; that one is known (its `display_type` values), so the tax and payment term
  lines don't print. A company's address fields are its partner's, which the database doesn't say
  either.
- Section numbers (R4.1, sections) are window counts over the document's lines; a subsection's
  restarts at each section, which a second level of the query computes.
- A nested loop's dataset joins its records to the document (and the line) and reads its columns
  the same way; a loop the query can't follow reads no rows, so its subreport stays hidden.
- What can't be read — a field computed in Python and not stored, a company-dependent value, an
  unknown field — reads `NULL` with a warning naming it, so the report still runs. A computed
  label (`display_name`, `tax_label`) reads the record's `name` instead, with a warning.

The documents are those of a required, multiple `ids` parameter (`WHERE d.id IN (:ids)`): Odoo
prints the records chosen in a list, and printing every invoice of a database by default would be
the wrong surprise. Table names follow Odoo's default (`res.partner` → `res_partner`); models that
choose another table, company-dependent values and datetimes in the user's time zone are on the
roadmap. The test reads a database shaped like Odoo's with made-up rows (a live test on a scratch
server); no row of a real database was read or committed.

## Text that grows and bands that shrink (R2.10)

The first import of a real Odoo invoice (R4.1) showed two things a banded layout of fixed boxes
can't do and HTML does without being asked: a line's description of four lines was cut to its first
words, and an invoice's footer, where most blocks are conditional, kept the room of every hidden
block, so the totals went to a page of their own. Both are now options of the report model, as
Crystal Reports and Access have them: `can_grow` on an element, `can_shrink` on a band. They are
off by default, so a report that places its boxes by hand keeps exactly the layout it had.

- A text that can grow is cut into lines at its line breaks, then between words (a word wider than
  the box between letters); it takes as many lines as it needs at the font's line height (1.2
  times its size, as the writers draw text), and never less than its box. Each line becomes an item
  of its own, so the PDF, HTML, DOCX and XLSX writers need no change.
- The band is cut into strips at its elements' top and bottom edges. Below an element that grew,
  everything moves down by its growth (the largest when several end on the same line); in a band
  that can shrink, a strip covered only by elements that aren't drawn (hidden by their condition,
  or a text with nothing to show) closes up. A strip that also holds a drawn element keeps its room,
  so a blank cell next to a filled one changes nothing. This is computed per row, before the band is
  placed, so a page break sees the band's real height.
- Text is measured in the layout (L3), which has no fonts: the widths are Liberation Sans' (Arial's
  metrics, the first font the PDF writer looks for), kept in a table of the Latin-1 characters,
  and a line fills at most 96 % of the box so a slightly wider font isn't cut. Measuring with the
  fonts the PDF embeds would mean the layout depending on the writer's fonts; it is on the roadmap.
- The QWeb importer marks the bands it makes as able to shrink and the text fields that end a line
  (a table cell, a value after its label) as able to grow, which is what the template's HTML does.
  Amounts don't grow: a number cut onto two lines would be misread.

## The external layout's blocks, grid rows and the contact widget (R4.1)

Odoo's invoice doesn't write its title or the customer's address itself: it sets them as blocks
of HTML (`<t t-set="address">…</t>`, `layout_document_title`, `information_block`) and calls
`web.external_layout`, whose own templates place them. The importer used to drop a `t-set` with a
body, so a real invoice came out with no title and no address. Such a block is now kept with the
condition it was set under, shown where its name is written out (`t-out="address"`), and placed
by the external layout as Odoo's documented layout places it: the information block on the left
half, the address in the right five twelfths, then the title as a heading. The layout's templates
aren't in the file and aren't read; their arrangement is written here from what they print.

- **Grid rows**: a `<div class="row">` whose children are columns (`col`, `col-6`, `col-md-5`,
  `offset-1`, `ms-auto`) lays them side by side, each from the row's top, the row as tall as its
  tallest column; plain `col`s share the twelfths left. A row holding a loop or a call is still
  read top to bottom, as those become bands or subreports of their own. Columns are placed once:
  a column hidden by its condition keeps its width, and a blank line in one column closes up only
  if the columns beside it have nothing at that height (the band shrinks by strips across its
  whole width). (Hidden columns now give their width up: see "Boxes side by side" below.)
- **The contact widget** (`t-options='{"widget": "contact", "fields": [...]}'`) writes a partner
  as lines: its name (after its company's, for a contact of a company), street, second street,
  postcode and city, country, then the phone, e-mail, website or VAT number when listed. Each line
  is a column of the query; a blank one takes no room. Countries that write addresses in another
  order are on the roadmap.
- **Words under different conditions on one line** (`<span t-if>Invoice</span><span
  t-elif>Credit Note</span> <span t-field="o.name"/>`) used to become a line each. They are now
  one formula, each word under its own condition (`TRIM(IF(…, "Invoice ", "") & … & [o.name])`),
  which reads as the HTML does; the same holds in a table cell whose pieces mix the cell's
  condition and their own.

## An invoice's tax totals, calls inside tables and names nothing sets (R4.1)

Odoo prints an invoice's totals from `tax_totals`, a dictionary computed in Python (subtotals,
tax groups, the total), through a template called inside the totals table. The first trial on
real invoices printed them only by accident: the call inside the table wasn't followed, and the
block in the company's currency, whose condition wasn't converted, showed in its place.

- **Calls inside a table** are followed like rows of the table, and a call's attributes
  (`tax_totals="o.tax_totals"`) are names in the called template, as QWeb passes them. A
  template that only makes another one primary under a new name (`inherit_id`, no content) is
  that one.
- **The values** are read from what the database stores, written in a table of the converter
  (`KNOWN_VALUES`), as the lines' domain and the company's address already are: the total and
  untaxed amounts are the move's own fields, the subtotal is the untaxed amount ("Untaxed
  Amount", as Odoo prints an invoice with no subtotals of its own), and the tax groups are a
  dataset of the move's tax lines summed by tax group, signed as the invoice shows them. The
  bases come from the tax lines' `tax_base_amount`, in the company's currency; for an invoice in
  another currency that is on the roadmap. The loop over the one subtotal is read once, so the
  tax groups inside it are a nested loop of the document like any other.
- **A name nothing sets** (`print_with_payments`, `proforma`, when the template printed isn't the
  one that sets them) is `None` in Odoo, so a condition on it is false. It is read that way, with
  a warning naming it, unless it is one of the values Odoo gives every report (`docs`, `company`,
  `report_type`…). A loop over something that isn't a path of the document (a Python list) no
  longer makes its variable a record whose keys are columns.
- `.get('key')` reads as a key, `'key' in dict` as the key having a value, and names starting with
  `display_` (but `display_name` and `display_type`) are flags, read by their value.

## Boxes side by side: grid columns give their width up when hidden (R4.1)

Odoo's invoice writes its dates, origin, reference and incoterm as a Bootstrap row of up to eight
plain `col`s, each under its condition. A column whose condition fails isn't in the HTML, and the
browser shares the row among the columns left: four of them take a quarter each. The importer
placed the eight columns once, an eighth each, so a real invoice showed its four values squeezed
into the left half, the reference cut onto five lines. A banded layout of fixed boxes can't do this
by itself, so it is now part of the report model rather than a trick of the importer.

- **The model**: an element may name the box it lies in (`flow`: a row number, the box's left edge
  and width as designed, and whether it grows). The boxes of a band with the same row number are
  a row; its elements are found by their box, so a box needs no list of its own and a report
  without boxes reads and renders as before (no format version change). The row spans its boxes,
  and the room between a box and the one before it (an `offset-1`) goes with the box.
- **The layout**, for each row of data: a box shows when one of its elements does (by its
  condition). When one is hidden, the shown boxes are laid from the row's left edge, each after its
  own room; those that don't grow keep their width (`col-6` moves left, as flex places it), and
  those that grow share what is left in proportion to their widths (equal for plain `col`s),
  never narrower than designed. The elements of a box move and widen with it, keeping where they
  were in it in proportion. This is computed before text that can grow is measured, so a value
  wraps at the width it has on that row. Images, barcodes, charts and cross-tabs move and widen too;
  a subreport keeps its place (its layout is computed once for its width).
- **Hidden, not blank**: a box gives its width up only when its elements are hidden, as a column
  under a false `t-if` is absent from the HTML; a column that is there with blank values keeps its
  room, as in the browser.
- **The importer** gives boxes to the columns of a grid row of two columns or more. A row inside a
  column moves with that column (its elements belong to the outer box), and a row with a column
  pushed right (`ms-auto`) keeps its places, as the room before that column depends on the others;
  both are on the roadmap.
- This is the idea of table cells that give their width to their neighbours in some report
  designers; ReportCraft has no table element, so it is a property of free elements instead, which
  is also what an imported grid row is.

## Table columns that ask for a share of the table (R4.1)

The importer gave a table's columns equal widths. Odoo's invoice has six: the description
squeezed into a sixth wrapped a line's text onto many lines while the amounts had room to spare.
In the browser the table is laid out by its content, and the description's cell says `w-100`
(as wide as the table), so it takes everything the other columns, as wide as their content, leave.

- A cell with Bootstrap's width classes (`w-25`, `w-50`, `w-75`, `w-100`), in any row of the
  table, gives its column that share. The other columns are as wide as their header's text
  (measured like other imported text) and never narrower than 20 mm, the room an amount takes;
  their values aren't known when importing, so they don't count.
- Columns asking for less than the whole table have their share, and the others are widened to
  fill the rest; a `w-100` column takes what the others leave, never less than a quarter of the
  table (the others are narrowed when needed). A table where no cell asks keeps equal columns, so
  the templates that imported well still do.

## Yes/no and text formats (R2.1)

Two formats complete the ones on fields: `boolean` writes a true or false value as words and
`text` writes a value in a case, between a prefix and a suffix.

- **Yes/no** reads a boolean, 1 or 0 (SQLite and CSV booleans) and the text `true`/`false`; any
  other value is written as it is, like the other formats. Without texts of its own it writes the
  report language's words, which are part of each locale's row (`Oui`/`Non`, `Ja`/`Nein`,
  `Sí`/`No`…), so a report in French says `Oui` whatever the reader's interface language. The
  designer shows those words as the hints of its two boxes. A box left empty in the file means
  the default; an empty text given (`"false_text": ""`) shows nothing, for a tick only when true.
- **Text** writes the value as text (numbers as they are, not in the locale's format, since an
  identifier such as `Ref. 1042` shouldn't get a thousands separator), in upper, lower or title
  case (title case as the `PROPER` formula writes it), between a prefix and a suffix. A blank value
  stays blank, without them, so `Tel. ` doesn't show alone.
- Text writes words, so XLSX gets the words as text, as the report shows them, rather than a
  typed number: a number with a prefix is a label. Yes/no is typed in XLSX since then (below).
- `report.check` warns when a yes/no format is on a numeric column (it won't apply), and the
  format's texts are at most 200 characters.

## Page breaks after a band, and rows per page (R2.10)

A band could start a new page (`page_break_before_if`, a group's `page_break_before`) but not end
one, and a detail band couldn't stop after a number of rows, which reports printed on forms and
title pages need.

- **`page_break_after_if`** is a formula, like the break before: when it holds for the band's
  row, the next band placed starts a new page. The request waits for a band that is shown (a
  hidden or empty band passes it on) and is dropped at the end of the report, so a break after the
  last band never adds a blank page. A page that is already new ignores it, so a group starting a
  page of its own after a band that asked for one gives one page, not two. `TRUE` breaks always
  (a report header on a page of its own); a group footer's `[branch] <> "Valence"` gives a page per
  branch but the last.
- **`rows_per_page`** on the detail band: when the page holds that many detail rows, the next one
  starts a new page. Only rows that are shown count; in labels (columns across) labels count. It is
  a whole number from 1 to 100,000, and on another band it is ignored with a warning.
- Page headers and footers never break the page: either set there is ignored with a warning, as the
  break before already was. Both are in `report.setBand` and the designer's band properties (rows
  per page for the detail band only).

## A title page without the page header and footer (R2.9)

A report header that breaks the page after it (R2.10) makes a title page, but the page header and
footer were printed on it too. Page headers and footers now have `hide_on_first_page`: on the
report's first page the page header takes no room (the title starts at the top margin) and the
page footer keeps its room, as a hidden page footer does, so the body ends at the same place on
every page. Page numbers still count the title page ("2 / 3" on the first page after it), as in
a printed document. It applies to the report's first page, not to each group's first page when a
group numbers its own pages. Margins of their own for page one are on the roadmap.

## Running totals (R2.2)

A report often shows, on each line, the total so far: a balance after each payment, a line
number, the amount carried from one line to the next. Crystal Reports has running total fields
and SSRS a `RunningValue` function; ReportCraft's formulas are Excel-style, so two functions do it:
`RUNNINGSUM([field])` and `RUNNINGCOUNT([field])`.

- They run over the rows the band summarises, in their order, up to the current row: in the
  detail band, the rows of its innermost group (all rows without groups); in a group header, the
  group's first row; in a group or report footer, all of them, which is the total. A page header
  or footer summarises no rows: blank. Running over an outer group, the whole report or the page
  (page totals) is on the roadmap.
- `RUNNINGSUM` adds as `SUM` does (numbers and numeric text, blanks and other text skipped) and an
  error stays from its row on; `RUNNINGCOUNT` counts the values that aren't blank, as `COUNTA`
  does, so `RUNNINGCOUNT([item])` numbers the lines.
- Speed: each group's values are computed once, in one pass, and kept with where each row is in
  the group (`formula::Memo`), so a group of a million rows costs a million steps, not a million
  squared. A running total depends on the current row, so an aggregate around it isn't
  remembered as one that doesn't.
- A named formula can't hold one: named formulas are computed before the layout, whose order
  running totals follow (totals over a group are allowed since; see below).

## A "data only" XLSX (R2.7)

The XLSX export copies the report's look (a row per line, a column per left edge), which is
right for reading but awkward to analyse: group headers and totals sit between the rows. The data
only export writes the detail rows alone, as an Excel table, the way Crystal Reports' "data only"
Excel export and SSRS's CSV export are used.

- What a row holds is what the report computes, not the raw query: the detail band's fields,
  formulas (running totals included), totals and parameters, with their formats, in the report's
  order (groups, then sort keys). So a formula column the report adds is there, and a column the
  report doesn't show isn't. Rows the detail band hides (`visible_if`) are left out; an element it
  hides leaves its cell blank, so columns stay aligned.
- The group fields come first, on every row: flattened, a row must say which group it belongs to.
  A group field the detail already shows isn't repeated.
- Headers: reports already title their columns with fixed text above them, so the header is the
  text whose span holds the column's centre (or whose centre lies in the column), looked for in
  the innermost group header first, then the page header, then the report header; text more than
  twice as wide as the column (a report title) doesn't count. Otherwise the field's name, or the
  formula. Excel needs table headers unique and not blank: a repeat gets ` 2`, a blank
  `Column N`.
- An Excel table (`rust_xlsxwriter::Table`) rather than plain cells: filters and banded rows come
  with it, and pivot tables read it by name. Excel can't make a table without a data row, so an
  empty report writes the header row alone, in bold.
- Fixed text, pictures, barcodes, lines, charts and subreports are left out: they aren't data.
  The subreports' rows as tables of their own, and CSV, are on the roadmap.

## Running totals over an outer group or the report (R2.2)

`RUNNINGSUM([field])` runs over the rows its band summarises, which in the detail band is the
innermost group. A ledger needs more: a balance that runs over a whole customer while the report
groups by customer and month, or a line number across the report. Crystal Reports' running totals
have a "reset" setting (never, on change of group, on change of field), SSRS's `RunningValue` a
scope. ReportCraft takes a second argument:

- `RUNNINGSUM([amount], [region])`: over the report's rows in their order, starting again where
  `region` changes. With an outer group's field, that is the outer group; any other field works
  too (it starts again wherever the value changes from one row to the next, as Crystal's "on
  change of field").
- `RUNNINGSUM([amount], "report")`: over every row of the report, never starting again. The word
  is the only text accepted: anything else is a syntax error, so a typo can't silently run over
  the band.
- A field rather than a group number or name: groups have no names in the model, and a field reads
  the same in the formula and in the group list.
- Every band reads the value at its current row: a group footer its group's last row (the total
  so far), and a page header or footer the row its page starts or ends with, so
  `RUNNINGSUM([amount], "report")` in a page footer is the amount carried forward. A subreport runs
  over its own rows.
- Speed: the report's order is walked once per field, function and reset field, and kept with
  each row's position (`formula::Memo`), as the band running totals are.

## Page totals (R2.2)

Long lists printed on paper carry a page total and the amount carried forward at the foot of each
page, and the amount brought forward at the top of the next. Until now page headers and footers
read a row (their page's first or last) but totalled none.

- A page footer totals the detail rows placed on its page: the writer keeps them as it places
  them, so whatever moved a row to the next page (a page break, a group kept together, labels
  across) is already settled. `SUM([amount])` and sum elements are the page total; `RUNNINGSUM`
  without a scope runs over the page's rows; `RUNNINGSUM([amount], "report")` is the amount
  carried forward. Group headers and footers and the report's bands aren't detail rows and don't
  count.
- A page header is drawn before its page is laid out, so it totals no rows; it reads the page's
  first row, so `RUNNINGSUM([amount], "report") - [amount]` is the amount brought forward. Totals
  there would need a second pass, as "page N / M" has; they are on the roadmap, and
  `report.validate` warns about them (an aggregate or a band running total in the page header).
- The old warning that page headers and footers "have no current row" went: it predates page
  bands reading their page's row (R4.1). Fields, pictures and conditions in page bands are fine.
- Rows read through a subreport (an imported invoice's lines) belong to the subreport, not to the
  page's detail rows: page totals over them are on the roadmap. A detail row whose subreport runs
  over several pages counts on the page it ends on.

## Page numbers in formulas (R2.2)

The "page N / M" element writes its text after the layout, when the page count is known. That is
enough for a footer, not for "Page 2 of 5" in the report's words, a footer shown on the last page
only, or "continued on the next page" everywhere but there. `PAGENUMBER()` and `TOTALPAGES()`
bring the numbers into formulas.

- `PAGENUMBER()` is known while a band is placed (the writer's page, counted from the last
  restart when a group numbers its own pages). `TOTALPAGES()` isn't: when a band formula (an
  element, or a condition) shows it, the report is laid out a second time with each page's count
  from the first. A count that moves the layout (a wider text that grows a band) gets a third and
  last layout; Crystal Reports and SSRS make the same two-pass trade. Reports that don't use it
  are laid out once.
- A spreadsheet or a data table is one page: 1 of 1. A subreport is laid out on a page of its own
  and then cut, so it doesn't know its page: `#N/A`, on the roadmap.
- Named formulas are computed per row before any layout: `#N/A` there, and `report.validate` warns.
- The layout's run order is the same for a given report and data, so the second layout differs
  from the first only where a page count changed what is drawn.

## Keep with next on the detail band and subreport headers (R2.3)

`keep_with_next` was honoured on group headers only. Two more cases leave a band alone:

- A group's footer (its total) at the top of a page, after the group's last row on the page
  before. On the detail band, `keep_with_next` now keeps a group's last row with the footers that
  close after it, and the last row of the report with the report footer too: when they don't fit
  after the row, the row moves on with them. Rows in the middle of a group keep nothing: keeping
  each row with the next would chain the whole group, which is `keep_together`'s job.
- Column titles at the bottom of a page with the first line on the next. In a subreport, bands are
  laid out on an endless page and cut into blocks the parent places; blocks now carry the band's
  "keep" (`Mark::keep`, `Block::keep`), and the parent places a kept block only where the next one
  fits after it (a chain of kept blocks needs room for all of them). A subreport's report header
  with `keep_with_next` (its column titles) therefore never ends a page alone; a group header
  inside a subreport keeps with its first row the same way.
- The main report's header always starts page one, so it can't move: keeping it with the first
  group would need a blank first page. It stays as it is, and `report.validate` doesn't flag it
  (the same report may be used as a subreport). Page bands, group footers and the report footer
  have nothing to keep with: `report.validate` warns.
- Heights are the bands' designed heights, as for group headers (a band that grows or shrinks is
  estimated at its design height).

## Widow and orphan control (R2.3)

A group that starts with its header and one row at the bottom of a page, or ends with its last
row and its total alone at the top of the next, is hard to read. `keep_with_next` fixes one band;
`keep_together` moves the whole group, which wastes pages when groups are long. Word processors
call the in-between "widow and orphan control"; report tools let a group keep a few rows together.

- One number per group, `min_rows`: at least that many of the group's detail rows together where
  it starts and where it ends. Separate widow and orphan counts (CSS `widows` and `orphans`) would
  double the setting for a case nobody asked for; it can be split later without a format change.
- Where the group starts, the header keeps the inner groups' headers and the first rows along (the
  most any group starting there asks for, never more than the group holds). Without a header (or a
  hidden one), the first detail row keeps the others with it.
- Where it ends, the row that starts the last N moves on when they don't fit after it, but only
  when at least N rows come before it in the group: otherwise the move would leave the start short.
  With `keep_with_next` on the detail band, the footers closing after the last row come too.
- Heights are estimated with the footers and headers of inner groups that fall between the rows.
  Since the follow-up the rows themselves are measured as they will show, by the writer that lays
  them out: a hidden row takes no room, a row whose text grows its grown height; the room asked
  below a row is the rest of the run after its own laid-out height, so a grown row doesn't ask for
  its growth twice. A row kept alone (no `min_rows` run) isn't measured, so reports without the
  option cost nothing more. The inner groups' footers and headers that fall between kept rows
  are measured the same way, each over its own group's rows (found by scanning back to the
  group's first row, only at a boundary inside a run).
- A request no page could hold (a header and 50 rows on an A6) is left out rather than moving the
  band to a page where it fails again: the layout falls back to what `keep_with_next` asks.
- Labels across have no "page bottom" for a row, so `min_rows` is ignored there, and
  `report.validate` says so; `min_rows: 1` does nothing and is flagged too. 0 and more than
  `MAX_ROWS_PER_PAGE` are refused.
- A report without groups and the rows of a subreport aren't covered yet (on the roadmap): there is
  no group to put the setting on.

## Totals in named formulas (R2.2)

A share of the group (`[amount] / SUM([amount])`) worked in a formula element, but not as a named
formula, so it couldn't be sorted on, grouped on, filtered with `visible_if` in another band, or
exported as a column of the data-only XLSX. Named formulas were refused when they summarised rows
because a row's group depended on the sort.

- It doesn't: a group is the rows with the same values in the group fields, whatever the order.
  So a total in a named formula summarises the rows of its row's innermost group (all group
  fields equal), or every row in a report without groups. Values are compared as the layout
  compares them to start a group.
- Formulas are now computed one column at a time, each after the formulas it reads, so a total
  reads a column that is complete. A formula that totals also comes after the named formulas the
  groups are on; a group on a formula that totals over its own groups is a circle, refused with
  the others.
- Each group's total is computed once (the aggregate memo, keyed by group), so a share over a
  million rows costs one sum per group.
- Totals count every row of the group, including rows a band's `visible_if` hides (hiding is a
  layout matter). Totals over an outer group (Crystal's `Sum({amount}, {region})`) need a second
  argument SUM doesn't have room for, as it takes several ranges: on the roadmap, perhaps as a
  function of its own.
- Running totals stay refused in named formulas: they follow the layout's order, which isn't
  known yet.

## Bands hidden when their data is blank (R2.10)

A band that prints "Note:" and a note, "Discount" and an amount, or a second address line shows
its label even when the value is blank. `visible_if` could hide it, but every such band needed a
formula repeating its fields. `hide_when_blank` says it once.

- What decides: the elements that show data (fields, formulas, totals, parameters, and barcodes
  and pictures read from a field). A band is blank when every one of them comes out blank (only
  spaces, after its format) or is hidden by its own `visible_if`. Fixed text, lines, boxes, page
  numbers and dates don't count: they are the labels and rules the band would print around the
  data.
- A band without data elements is never blank (a band of fixed text is meant to show), and
  `report.validate` warns that the option does nothing there.
- Charts, cross-tabs and subreports count as data too (since the follow-up): a chart is blank
  when it has no category to draw (no rows to sum up, or fields it can't find), a cross-tab when
  it has no rows to sum up (or a field it can't find), a subreport when it has no rows for the
  current row, even when it would print its titles (`hide_when_empty` off): titles over nothing
  are no data. An empty chart would draw only its axes and title.
- A subreport whose dataset or link field can't be found is not blank: the render goes on and
  reports what is missing, rather than a band silently disappearing.
- A total is not blank: `SUM` of nothing is 0. A formula returning `""` is (as in the golden
  report, `IF(SUM([amount]) > 1000, SUM([amount]), "")`).
- It works with `visible_if` (both must let the band show) and takes no room when hidden, as a
  band hidden by `visible_if` does; a page footer hidden this way keeps its room, as the body ends
  at the same place on every page.

## Page ranges in exports (R2.8)

Printing could pick pages (`"1-3,5"`); exports couldn't, so sending the last page of a long
statement meant printing to a PDF printer. `report.render` now takes the same `pages` text and
cuts the laid-out document with the same `select_pages`, so a range means the same thing printed
or exported.

- The pages keep their numbers and the report's page count: page 3 of 5 still says "3 / 5", as a
  printed page would. A file that renumbers its pages would say something the report didn't.
- HTML, PDF, DOCX and JSON (the laid-out pages) take it. An XLSX is one continuous sheet without
  pages, so a range is refused with a message rather than ignored; the data-only XLSX has no pages
  either.
- A blank range is no range (every page); one that names no page is an error, as for printing.
- In the designer the range is a field in the File menu, right above the export items, so it is
  in sight each time it applies; it is not saved with the report (a range is about one export).
  The PDF, HTML and Word exports keep it; Excel, which has no pages, leaves it aside rather than
  failing on a range typed for the PDF. A range past the end leaves no file and says why.

## Data only as CSV (R2.7)

The data-only XLSX serves Excel; databases, scripts and BI tools read CSV. The CSV holds the same
table (`layout::detail_table`), written by `DataTable::to_csv` in the layout crate, so it builds for
the browser too.

- RFC 4180: a header line, fields quoted only when they hold the separator, a quote or a line
  break, CRLF line ends, UTF-8 without a byte-order mark (tools that read CSV choke on one more
  often than Excel needs one).
- Values raw, not formatted: `1234.5` rather than `1,234.50 €`, `TRUE`, ISO dates. Formatted
  numbers depend on the report's language and would have to be parsed back; the XLSX is there for
  people who want the report's formats. Text stays as the report shows it.
- CSV injection: a text cell starting with `=`, `+`, `-`, `@`, a tab or a carriage return would
  run as a formula when the file is opened in a spreadsheet (data comes from databases anyone may
  have written to). Such text gets a leading `'`, as OWASP advises; numbers are written from their
  value, so a negative amount is not touched.
- The separator is `,` by default, `;`, tab or `|` on request (a French Excel opens `;` files
  directly, though it still reads `1234.5` as text: the XLSX is the better file for it).
- `csv` without `dataOnly` is refused rather than guessed: a report's layout has no CSV form.
- In the designer the separator is picked in a submenu (File ▸ Export CSV (data only) ▸ Comma…,
  Semicolon…, Tab…, Vertical bar…) rather than an options window: one click more than before, and
  nothing is remembered that a later export could silently reuse.

## Barcodes too fine to print (R2.11)

A barcode fits its box whatever its value: a long Code 128 in a narrow box gets bars a tenth of a
millimetre wide, which a 300 dpi office printer smudges and a scanner can't read. The report looks
right on screen, so the problem shows only at the warehouse.

- The layout measures each barcode's module (bar or square) as the writers draw it: a linear code
  spreads its modules and quiet zone across the element's width, a matrix code fits a square.
  Under 0.25 mm (the usual floor for thermal and laser printers at 203–300 dpi, about 3 dots),
  it warns.
- Once per element, not per row: a label sheet of 500 codes gives one line. In a subreport, the
  element is warned about once whichever parent row met it first.
- The layout had no way to say anything: `Document` gains `warnings` (left out of JSON when
  empty, so documents read before still read). `report.render` puts them before the writer's own
  (missing glyphs, pictures left out), in every format; `file.print` too. The CLI prints them, the
  designer shows them in its status line after an export.
- A barcode of a field is checked only when the rows are laid out: its module width depends on
  the value. A fixed-text barcode is checked by `report.validate` too (a warning at the element),
  with the same computation, which moved to the barcode crate (`Symbol::module_mm`,
  `bars_height`, `MIN_MODULE_MM`) so the check and the render can't disagree.
- The designer's preview lists them above the pages, in orange with a ⚠, as soon as the preview
  is laid out: the warning is seen while the box is being sized, not after the export. It is the
  same document the export would lay out, so the two never disagree.

## Starting at a given label (R2.12)

A sheet of labels used for three parcels yesterday has its first three positions gone. Printing
today's must start at the fourth, or the sheet is wasted.

- It belongs to the print run, not to the report: the same label report starts at a different
  position every time. So it is a render option (`"skipLabels": N`, the positions already used),
  passed to the layout as a reserved render value (`@skip_labels`, like `@printed_at`), not a
  field of the report file.
- Counted as the sheet is filled: row by row with `column_order: across`, column by column
  down. The first label goes into position N + 1 on page one; the next pages are whole sheets.
  `rows_per_page` counts the skipped positions as used.
- Only the main report skips (a subreport has no sheet), and an XLSX or CSV has no sheet:
  `report.render` refuses the option there; the continuous layout drops it.
- More positions than page one holds is an error rather than a blank first page: it is almost
  always a typo (a sheet of 24 asked to skip 42).
- In a single-column report it leaves N rows' room at the top: harmless, and right for a roll of
  label sheets one label wide.

## Yes/no typed in XLSX (R2.1)

A yes/no column written as the words `Oui`/`Non` reads right in Excel but can't be counted or
summed, and a filter lists words that change with the report's language.

- Excel shows no number format on a TRUE/FALSE cell: a boolean cell would say `VRAI`/`FAUX` in a
  French Excel, not the report's words, and a tick format (`✓` or nothing) can't be shown at all.
  So a yes/no value is written as 1 or 0 under the format `"Oui";"Oui";"Non"` (positive; negative;
  zero): it shows the report's words, filters on them, and `SUM` counts the yeses.
- The layout keeps the value typed (`Value::Bool`, from a boolean, 1 or 0, or `true`/`false`)
  with the words resolved in the report's language, so the XLSX writer needs no locale. A value
  yes/no can't read (`maybe`) stays untyped text, as the report writes it.
- Quotes and backslashes in the words can't be written inside an Excel format literal: they are
  left out of the format (the PDF still shows them).
- The data-only XLSX does the same per cell. The data-only CSV writes the value raw, `TRUE` or
  `FALSE`, like the other raw values (it wrote the words before).

## Dates stored as numbers (R2.1)

Many databases keep dates as numbers: SQLite applications and logs as Unix seconds, JavaScript
and Java as milliseconds, spreadsheets imported into a database as Excel serials. The date format
read only ISO text, so those columns printed as `1796481000`.

- How a number counts can't be guessed (46361 is a plausible Unix time and an Excel date 1970 and
  2026 apart), so the date format says it: `from: "unix" | "unix_ms" | "excel"`. Without it a
  number stays a number, as before, and `report.validate` warns on a numeric column; with it on a
  text column, it warns that text dates are read as they are.
- The number becomes the ISO date it stands for before anything else, so the pattern, the
  language's names and the writers all see an ordinary date: XLSX gets a real date cell, the
  data-only CSV the ISO text. A time of exactly midnight gives the date alone.
- Unix times are in UTC. A report time zone (or the viewer's) is on the roadmap; until then an
  Odoo-style UTC datetime and a Unix time print the same way.
- Excel's 1900 calendar has a 29 February 1900 (day 60) that never was: days before it count
  from 1899-12-31, days after from 1899-12-30, so both 1 January 1900 and today come out right;
  day 60 itself prints as 1 March.
- Values out of chrono's range (1e300) stay as they are rather than failing the render.

## More symbologies: Code 39, EAN-8, UPC-A (R2.11)

Equipment labels and small packages use other codes than Code 128 and EAN-13: Code 39 on asset
tags and older warehouse systems, EAN-8 on small items, UPC-A on goods from North America.

- EAN-8 and UPC-A share the EAN-13 code: digits with the check digit added (7 or 11 digits) or
  verified (8 or 12), weights 3 and 1 from the right. An UPC-A is drawn as the EAN-13 that starts
  with 0 (the standard defines it so), with its 12 digits under the bars.
- Code 39 takes the 43 characters of its table and refuses lower case rather than changing the
  value: a reader would give back capitals, not what the data said. `*` is only start and stop.
  Wide elements are 3 modules (the standard allows 2 to 3; 3 reads best on poor printers), with a
  narrow gap between characters. No check character by default: it is optional and readers don't
  expect it unless told (see below for `check`).
- Full ASCII Code 39 (lower case as two-character pairs) is left for when someone needs it, with
  GS1-128 and DataMatrix.
- Checked with zxing-cpp on a rendered page: every symbol decodes to its value, and the UPC-A
  symbols are recognised as UPC-A when the reader is told to look for UPC-A only.

## Code 39's check character (R2.11)

- `check` on a barcode element adds Code 39's modulo 43 check character after the value: the sum
  of the characters' places in the table (0–9, A–Z, `-`, `.`, space, `$`, `/`, `+`, `%`), modulo 43.
  It is printed under the bars too, as Odoo prints it. Off by default, as before; the designer
  shows the box for Code 39 only, and other symbologies ignore it (EAN and UPC have a check digit
  of their own, Code 128 and QR one the reader never shows).
- An option of the element rather than a symbology of its own: the same Code 39, which a user
  turns on when the reader expects it; it sits beside `ec_level`, the QR's own option.
- Odoo draws barcodes with reportlab, whose Code 39 (`Standard39`, `Extended39`) adds the check
  character unless told not to, and Odoo doesn't tell it: a QWeb import turns `check` on, so the
  printed code is the one Odoo prints. Checked against reportlab itself (Odoo's own copy) on seven
  values, and with zxing-cpp on a rendered page.

## UPC-E (R2.11)

The short UPC on small North American packs (cans, cosmetics): an UPC-A whose zeros are left out.

- Written 6 digits (number system 0, the usual one), 7 (number system 0 or 1 first) or 8 (with the
  check digit, verified, as for the other EAN codes). Its printed text is those 8 digits.
- The check digit is the UPC-A's the six digits stand for: the last of the six says where the
  manufacturer's number ends and the zeros go (0–2, 3, 4, 5–9), as the standard expands it.
- No digit is written for the number system and check digit: they are carried by which of the
  six use set A or set B, EAN-13's pattern for that digit turned round for number system 0.
  51 modules, a 6-module end guard, 9 light modules of quiet zone like UPC-A.
- An UPC-A value isn't compressed into UPC-E automatically: the user picks the symbology, and a
  code that has no short form would then fail on some rows only.
- Checked with zxing-cpp on a rendered page: the five test values decode as UPC-E to the UPC-A
  they stand for, number system 1 included (`1234565` → `123456000056`).

## Pictures that cover their box, and their position (R2.4)

A photo in a square box (a product, a badge) was either shrunk with blank bars or stretched.

- `"fit": "cover"` fills the box with the picture kept in proportion; what overflows is cut off.
  The layout cuts the pixels itself and hands the writers a picture exactly the box's size, so
  HTML, PDF, DOCX, XLSX and print need nothing new, and no writer can draw the overflow by
  mistake. The cut part is a PNG sampled down to print resolution (300 dpi): a JPEG photo grows a
  little, which a report of a few pictures can afford; there is no JPEG encoder in the tree.
- An embedded picture is cut once per render and shared by every row and page; a picture read
  from a field is new each row, so it is cut each row (keyed by the element, never by the
  picture's address, which a freed picture can hand to the next row's).
- A picture that can't be decoded isn't dropped silently: it goes uncut, kept in proportion, and
  the writers report it damaged as before.
- One `anchor` (start, centre, end) rather than a horizontal and a vertical alignment: kept in
  proportion or covering, a picture leaves room or overflows on one side only, so a second
  setting would never do anything. Start is the left or the top, whichever side it is.
- The designer's canvas draws the overflowing picture clipped to the element's box, the same
  part the layout keeps.

## Subreport results handed to the parent (R2.5)

§8 asks subreports to "expose results to the parent when explicitly configured". The common case
is an invoice whose payments (or lines) come from a subreport: the parent wants what was paid to
print what is still due, total it per customer, or hide paid invoices.

- A result is a total of the rows the subreport shows for a parent row (`function` of `field`),
  named in the subreport element (`results`): the explicit configuration §8 asks for.
- It becomes a column of the parent's rows, computed before the layout, rather than a value the
  layout passes back while placing the subreport (Crystal's shared variables). A column works
  everywhere a field does: formulas, group and report totals, sorting, `visible_if`, the
  data-only XLSX; and it doesn't depend on where the subreport sits on the page, or on whether
  it is hidden (`hide_when_empty`, `visible_if`): only its links choose the rows.
- Computed before the parent's named formulas, so they can read results (`[total] - [paid]`).
  The price: a subreport handing results can't be linked by a named formula (it would be
  computed after); `validate` says so rather than leaving the result empty.
- The field may be one of the subreport's own formulas: then its rows are computed per parent
  row, as the subreport computes them when it is laid out (a formula over its rows, such as a
  share of their total, gives the same value in both).
- A sum or count over no rows is 0, not blank: an invoice without payments has paid 0, and
  `[total] - [paid]` stays a number. An average, minimum or maximum over no rows stays blank.
- Rows are matched by the same link keys as the subreport's layout (`1` matches `"1"`, a
  missing value matches nothing).

## Labels already used, in the designer's exports (R2.12)

Printing could start at label N; a PDF exported from the designer to print later couldn't.

- The File menu shows "Labels already used" beside the pages, only for a report in columns: on a
  report in one column the setting would leave blank rows at the top, which nobody asks for.
- It applies to the PDF, HTML and Word exports and is left out of Excel (a continuous sheet has
  no label positions): `report.render` refuses `skipLabels` with xlsx, and the menu shouldn't make
  an export fail for a setting meant for another format.
- It is kept apart from the print window's own setting: an export made now and a print made later
  are often for different sheets.

## Text where a number is needed (R2.14)

`report.validate` found unknown fields but not `[item] * 2` on a text column, which only shows as
`#VALUE!` once rendered.

- The data's columns have a type but text columns also hold dates (the data has no date type):
  `[when] + 1` is right on them. So only what fails for words and dates alike is flagged: `*`,
  `/`, `^`, unary minus, `%`, SUM and AVERAGE (dates are left out of a sum), and the maths
  functions (ROUND, ABS, MOD…). `+` and `-` are not, MIN and MAX neither (they pick dates).
- Only a field given directly counts. Following types through `IF`, `VALUE` or a named formula
  would need a type for every function's result; a field given directly is the mistake people
  make (the wrong field picked), and it never gives a false alarm through a conversion.
- A warning, not an error: a text column of numbers written as text (a `varchar` of amounts)
  computes correctly, as Excel does. Each field is named once per formula.

## Blank rows that fill a form (R2.10)

A delivery note or an invoice printed as a form has a ruled table of a fixed number of lines, and
the totals sit below it at the same place on every page, however many lines the document has.

- `fill_rows` on the detail band, with `rows_per_page`: after the last row of each outermost
  group (each document; the report, without groups), blank rows fill the page up to that count,
  before the group's footer. A blank row draws the band's lines and boxes only: its fields,
  formulas, pictures and barcodes would have no row to show, and a formula there would print 0
  or an error.
- Never past the page footer, and never a new page for blank rows alone; not in labels or
  columns, where a "row" is a cell, nor in subreports, which have no page of their own.
- Blank rows count as rows of the page, not as data: page totals, running totals and
  `hide_when_blank` don't see them.
- While at it: a page that held exactly `rows_per_page` rows when a group ended left the next
  group's header alone at its bottom (the row count only broke the page before the next row). A
  group starting on a full page now starts on the next one. No golden report changed.

## Odoo's barcodes in QWeb imports (R2.11, R4.1)

Odoo draws barcodes as pictures its server makes: the `barcode` widget on a field
(`t-options="{'widget': 'barcode', 'symbology': 'EAN13', …}"`) and `<img>` pointing at
`/report/barcode/`. An import left them out as unread pictures; labels, badges and delivery
notes lost their barcode.

- Both become barcode elements of the field, so they print sharp in every format and scan.
  The URL is read in the forms Odoo's own templates use (surveyed in its addons): `TYPE/VALUE`
  and `?barcode_type=TYPE&value=VALUE`, written as a `t-attf-src` with `{{ }}`, or a `t-att-src`
  joining quoted text with `+` or filling `%s` from a tuple; `quote_plus()` and `str()` around
  the field are dropped. Anything else is left out with a note, as before.
- A value built from several fields and text (`'/report/barcode/QR/' + o.name + '/' + o.vat`,
  `{{ o.name }}-{{ o.lot_id.name }}`) becomes a named formula, `barcode_value_1`, `_2`…, that
  joins them (`[o.name] & "/" & [o.vat]`), and the barcode reads it as a field. A barcode keeps
  one field, as in the model; the formula is declared in the report whose band holds the barcode
  (a nested loop's subreport has its own), so it is computed over the rows that band shows, and
  the user sees and edits it with the report's other formulas.
- Symbologies by Odoo's (reportlab's) names: Code128, EAN13, EAN8, UPCA, QR, Standard39 and
  Extended39 (as Code 39). Odoo's `auto` picks EAN when the value is one: it becomes Code 128,
  which reads any value; the user can switch it. Others (PDF417, DataMatrix…) are left out with
  a note.
- Size: the picture's CSS (`img_style`, or the `<img>` style) in millimetres, else the pixel
  size asked of Odoo at 96 per inch, as a browser shows it; a QR code stays square. The text
  under a linear code follows `humanreadable` (off by default, as in Odoo), the QR level
  `barLevel` (L by default).
- In a table cell (a delivery note's product barcode, a lot's QR code), barcodes and pictures go
  in the cell's column, under the cell's text, one under the other, no wider than the cell (a
  QR code shrinks to stay square); the row is as tall as its tallest cell. A cell's text is still
  one line, which grows: what lies below it in the band moves down when it wraps, as for any
  text that can grow, so a long product name pushes its barcode down rather than over it.

## Named undo steps (R3.4)

- Each undo step keeps a name: the label of the command that made it, so the CLI and MCP get
  names with nothing to do. A command's label describes the command ("Element properties"), not
  always the gesture: the designer names its canvas gestures itself ("Move element", "Resize
  element", "Change picture") through `Session::execute_as`.
- The name is given with the command, not set afterwards: a command that changes nothing makes
  no step, and renaming "the last step" then would rename an older one.
- The menu reads "Undo Move element" (French "Annuler : Déplacer l'élément"); the step names are
  translated like any interface text. "Undo" and "Redo" had no French yet: added.

## Filters in the preview (R5.1)

The second piece of the dashboards: click a bar and see the whole report for that category, as
Power BI's cross-filtering does.

- A filter belongs to the session, not to the report: a field and the values kept. Every render
  of the preview, print and export lays the report out over the rows the filters keep, so totals,
  groups, charts and KPI tiles all follow (first done in the engine; the layout applies them since
  slicers, see below). Saving never writes them; opening or creating a report clears them. A filter on a
  field the data doesn't have is kept but ignored (`view.filters` lists it), as the data may come
  back with it.
- Values compare as written by `Value::to_string()`: a chart's category is its text, the same
  for every kind of field, and a filter stays plain JSON for the CLI.
- The layout says what each item stands for (`Item::pick`: field and value) for the parts a user
  clicks: bars, points, pie wedges, legend swatches and texts, cross-tab headings. The preview hit-
  tests them topmost first, wedges by their polygon (even-odd) and the rest by their box widened by
  a pixel. Writers ignore picks; the JSON render shows them, which tools can use.
- A plain click sets the filter to that value (or removes it when it was the only one), Ctrl/⌘+click
  adds or removes the value: Power BI's rule. The picked chart is filtered with the rest for now
  (it then shows one bar); highlighting it instead is a follow-up.

## Slicers (R5.1)

Power BI's slicer: the list of a field's values next to the charts, the kept ones ticked.

- A slicer lists the values over **all** the rows, not the filtered ones: once Lyon is kept, the
  other branches must stay there to be clicked. So the layout now applies the filters itself
  (`render_view`, `render_continuous_view`, `filtered`): it computes named formulas and subreport
  results first, keeps the unfiltered rows for slicers, and lays the report out over the kept ones.
  Filters may therefore name a formula field (a chart's category often is one). The engine passes
  `Session::filters` to those functions; `shown_rows` (base fields only) is left for the detail-
  table export and the row count of `view.filters`.
- Each line is a tick box and the value, both picking `{field, value}`, so the preview's click
  rules (click, Ctrl+click) are the ones of charts, with no new code in the designer. Ticked values
  are bold with a filled box; with no filter on the field, nothing is ticked (all rows show), as in
  Power BI.
- Blank values are left out for now (Power BI shows "(Blank)"): the layout has no word for it in
  each language yet, and a filter on a blank value would need its own spelling in `Filter`.
- Values that don't fit the element's height end with "… +N", the count of those left out, a
  form that needs no translation.
- `--filter FIELD=VALUE` (repeatable) in `render` and `print` sets the filters after the report is
  loaded, since loading a report clears them.

## DOCX dashboards as frames (R5.1)

The DOCX writer keeps reports editable by writing each line of text as a paragraph, one below
the other, at its height. A dashboard breaks that: a KPI total in 40 pt beside a slicer's 10 pt
lines ends lower than the slicer's next line starts, so the flow pushed every later line down
(slicer values, the tile's target line, the pie's legend all fell below their boxes).

- A page whose flow would push a line more than 2 mm below its place is written with frames
  (`w:framePr`, anchored to the page, at the item's position, as wide as its box and at least one
  line high). Its first paragraph is an empty anchor that holds the page break and the pictures.
- The rest keep the flow: 2 mm lets a title set a little tight above its subtitle stay editable
  paragraphs (the sample report gives the same `document.xml` as before), and pages are decided
  one by one, so a report with a dashboard page keeps its other pages flowing.
- Frames rather than text boxes (`wps:txbx`): docx-rs writes frames and not text boxes, Word and
  WordCraft both place them, and a framed paragraph is still plain editable text. The whole page
  is framed, not only the lines that overlap, so no flowing text wraps around a frame (Word's
  wrapping around frames is hard to predict without Word to check).
- docx-rs writes `hSpace`/`vSpace` as `w:h_space`/`w:v_space` (not the schema's names): they are
  left unset.

## Highlighting the chart a filter was picked from (R5.1)

Filtering every chart made the one just clicked collapse to a single bar: nothing left to click
next, and no context. Power BI highlights that visual instead.

- A chart whose category has a filter is drawn over the rows the *other* filters keep, every
  category shown, those the filter leaves out washed 70 % towards white (wedges and legend
  swatches too). With two filters (branch and item), each chart highlights its own and is filtered
  by the other; KPI tiles, totals and detail rows apply both.
- Only charts of the report header and footer (`Writer::whole_report`): a chart in a group footer
  charts its group's rows, and highlighting there would bring back other groups' categories. The
  first try compared the number of rows summarised with the report's, which a group footer meets
  when one group is left; a test pins that case.
- Picks are unchanged, so a click on a faded bar sets the filter to it (or adds it with Ctrl).

## Pages fitted to their content (R5.1)

A dashboard is one screen of tiles and charts, not a sheet of A4: printed on a page as tall as
the paper, it leaves half the page blank, and a PDF of it sent by mail looks like a form left
unfinished. Power BI's pages have a size of their own for the same reason.

- `PageSetup::fit_to_content`, a plain switch saved only when on: old files read unchanged, no
  format version. The width stays the paper's (or `width_mm`, turned by the orientation), since
  the bands' elements are placed against it; only the height is fitted. Fitting the width to the
  elements as well is left for later.
- The layout lays the report out twice: once without the page footer, on a page of 5 m, to
  measure where the last band ends (`Writer::content_bottom`, the lowest point reached before the
  footer); then, when there is a page footer, again on a page of exactly that height plus the
  footer and the bottom margin, so the footer is drawn where it always is, at the bottom of the
  page, with its page totals and page number. Moving the footer's items after one layout would
  have needed to tell them apart from the bands' items. Without a footer the first layout is the
  answer, its height cut down. The comparisons' existing 1e-9 mm tolerance keeps the last band on
  the page; a slack of 0.01 mm was tried first and showed as a footer 0.01 mm lower than measured.
- Page breaks are ignored (a group's `page_break_before`, a band's `page_break_before_if`,
  `page_break_after_if` and `rows_per_page`): "one page" is the point. Columns are refused by
  `Report::validate` rather than ignored: on an endless page the first column never ends, and a
  silent change of layout would surprise more than an error.
- 5 m is the largest page `Report::validate` allows (and a little under PDF's own limit of
  200 inches). Content taller than that (a detail band over thousands of rows) is cut into
  pages of 5 m with a warning rather than refused: the preview of a report must not fail because
  someone ticked a box on a long list.
- The designer's canvas still draws bands, not the page, so it needs nothing; the preview, the
  exports and printing read the document's size. Printing a fitted page on a printer is left to
  the system's dialog (`--fit` scales it to the paper).

## Value scales on charts (R5.1)

Bars with a total written over each are fine for four branches; a dashboard reader expects the
scale on the left and gridlines, as Power BI and spreadsheets draw them, and reads a bar's height
against it.

- `axis` and `hide_values` on `Content::Chart`, plain switches saved only when on: old files read
  unchanged, no format version. A chart inserted in the designer starts with the scale (and its
  data labels): what a dashboard author expects; a file without the key keeps today's drawing,
  which the `charts` golden snapshot pins.
- Steps are 1, 2, 2.5 or 5 times a power of ten, the smallest giving at most one step per 6 mm of
  plot (at most 10): the round numbers people read at a glance. The scale always includes zero,
  since bars stand on it, and ends on whole steps, with a slack of 1e-9 so that floating-point
  noise (3.0000000001 steps) doesn't add a step.
- The scale's values use the chart's number, currency or percent format with the step's own
  decimals (a step of 250 writes `250 €`, not `250.00 €`; a step of 2.5 keeps one decimal however
  many the format asks), so values never repeat and never carry noise. Any other format writes a
  grouped number.
- The values take the width their longest one needs (Liberation Sans' metrics, as text that
  grows), at most a third of the chart, and the plot moves right by that much; gridlines are 0.1 mm
  in a light grey drawn before the bars, the zero line stays the 0.2 mm axis. Everything is still
  items (lines and texts), so every writer draws the scale with no new code.
- Totals written under bars that go below zero used to fall onto the categories' names (the most
  negative bar reached the plot's bottom): such a chart now keeps a line of room between the plot
  and the names. Charts without negative values are unchanged.

## Charts split into series (R5.1)

Power BI's clustered and stacked columns and its multi-line charts: the same category axis, each
total split by a second field (a region, an item, a year).

- One field, `series`, whose values are the series, rather than a list of value fields: it is
  what a dashboard of rentals asks most (amount by branch and item), it fits the existing
  `value`/`function` pair, and a chart stays one aggregate. Several value fields (sales and costs
  side by side) are left for later.
- Categories and series are both taken in the order they first appear, as categories already
  were: the report's sort decides both, with nothing more to set. At most 24 series (60
  categories, as before); the rest are left out.
- A category with no row in a series has no bar there (its place stays empty, as in Power BI's
  clustered columns), no part in its stack, and breaks that series' line: drawing a zero would
  claim a total of zero, which a count or an average doesn't mean. A category with no total in
  any series is left out, as before.
- Stacking puts the parts above zero upwards and those below zero downwards from it, the usual
  rule, so the scale covers the stacks' ends. Each part's total is written inside it, in white
  (dark on a faded part), only when the part is at least a line high; a total over the whole stack
  is left for later.
- The legend sits above the plot, a swatch and the name per series, wrapping onto at most three
  lines and half the chart's height; a series that doesn't fit is left out of it, not of the plot.
  Entries pick `{series field, value}`, so a click on one filters on its series with the
  preview's existing click rules (no new designer code); bars and points still pick their
  category.
- Highlighting (see above) now looks at the series field too: a chart of the report header or
  footer whose series the viewer filters on keeps every series and fades the others; with filters
  on both, only the parts kept by both stay in colour.
- Without `series`, every item comes out as before (one series named "", drawn in the same order,
  with the same picks): the existing chart snapshots are unchanged. Pies ignore `series`.


## Native charts in XLSX exports (R5.1)

An XLSX export dropped a chart's bars, lines and wedges with a warning, while its labels (totals,
scale, legend, category names) landed in cells all over the sheet. Spreadsheet users expect a
chart they can restyle, over numbers they can read; that is what SSRS's and Power BI's Excel
exports give.

- The layout keeps a chart's totals on the page: `Item::chart` is `ChartPart::Frame` on an item
  over the chart's whole box (no text, no shape) holding `ChartData` (categories, series, totals,
  colours, format and switches), and `ChartPart::Drawn` on every item drawing it. Writers that
  draw shapes keep drawing the items and skip the frame (it has no text, and HTML leaves it out);
  the XLSX writer does the reverse. A marker on each item rather than "everything inside the
  frame's box": an element placed over a chart stays in the sheet, and a subreport's items moved
  to another page keep their marker. An optional field, skipped when empty, so saved documents
  and the other writers are unchanged; golden snapshots print the frame with its totals, which
  now pins the numbers each chart was drawn from.
- `ChartData` holds what the chart draws, not the report's rows: the categories with a total (a
  pie's above zero only, as its wedges), the series in order, `None` where a category has no row
  in a series. The colours are those the layout drew, a series' own (as its legend shows it) and
  each part's, faded where the viewer's filter leaves it out, so a highlighted chart stays
  highlighted in Excel (as points of their own colour).
- The totals go on a second sheet named in the report's language ("Données des graphiques",
  `LocaleStyle::chart_data`; the document now carries the report's locale): one table per chart,
  one below the other, its title, then the category field and the series' names (the value field
  without series) as headings, the totals typed in the chart's number format. Charts in Excel
  must read cells; a sheet of their own keeps the report's sheet as the report reads, and gives
  the reader the numbers behind each chart.
- Bars are Excel's columns (stacked when stacked), 70 % of a category's width as drawn; lines
  have square markers and break where a category has no total (Excel's gaps for empty cells);
  pies have their shares written on the wedges, as the drawn legend has them. Titles, legend
  (top for series, right for pies, hidden otherwise), the value scale with light gridlines in the
  chart's format, or no scale, and data labels follow the element. Stacked totals are white,
  dark in a series with faded parts (labels are set per series, not per part).
- The chart is anchored like a picture: on the first line of text starting within its height,
  or a row of its own, the row grown to its height (Excel's limit of 409 pt is about 14 cm; a
  taller chart overlaps the rows below). A chart with no totals is left out, and with no chart
  there is no second sheet.

## Category names that don't fit (R5.1)

A chart's category names were written in their slot whatever their length, so item names ran
into each other ("Scaffold towGenerator 6Pressure wa") and 31 days of a month were an unreadable
strip. Spreadsheets and Power BI tilt the names, then thin them out or shorten them.

- No tilting yet: every writer would need rotated text (HTML, PDF, the preview, and DOCX, whose
  paragraphs can't turn). Two lines instead, which every writer draws today: names that fit stay
  on one line (charts whose names fit are drawn exactly as before), else the names take two lines
  cut between words, and what still doesn't fit (a word too long, a third line) is cut short with
  "…". The plot gives up one line (3 mm at 7 pt) for it, and the scale is worked out again for the
  shorter plot. Names keep 1 mm between them.
- Slots narrower than 6 mm (about five characters) can't hold a name that doesn't already fit:
  only every few categories' names are written, as few as gives each of them room for one line
  (dates), else two lines of at least 6 mm, else 20 mm where the rest is shortened. The bars and
  points are all drawn; a click on one still filters on its category.
- Names written that way are centred under their category, in the room of the slots between
  them, so they never run into each other. The first one written is the first whose name stays
  inside the chart when centred (the scale's room on the left counts as inside), and a last one
  that would run past the chart's right edge is left out: the names stay evenly spaced (1, 7,
  13… with a scale; 3, 8, 13… without) rather than the first pushed aside and the next dropped.
- The writers clip text to its box, so a name's box is the room it is given, never shifted: the
  box of a first or last name may reach outside the chart, its text doesn't.

## Stack totals and 100 % stacked bars (R5.1)

Stacked bars wrote each part's total inside it, but not what the stack adds up to, which is
what a reader looks for first; and comparing shares between categories of very different sizes
needs bars of the same height.

- **The stack's total** is written over the stack, in the slot's width like the totals over
  plain bars, and is the sum of its parts (those below zero taken off). A stack with no part
  above zero has it under its bottom, and the plot keeps room for it there, as for plain bars
  below zero. It is left out with the other totals (`hide_values`), and a click on it filters on
  its category.
- **100 %** (`percent`, only for stacked bars with series) shows each part as its share of the
  sum of the category's parts' sizes, so a category with parts below zero still adds up to 100 %
  of its bar, with those below zero hanging under the axis. The shares are written in a percent
  format with no decimals (they are read against each other, not added up), the scale in
  percent whatever the chart's format, and no total over the stacks (each would be 100 %).
- In XLSX, a 100 % chart is Excel's own "100 % stacked column" over the same totals table: Excel
  works the shares out, so the sheet keeps the real totals for anyone reworking the chart. The
  stack totals are not written in XLSX yet: Excel has no label over a stack, and the usual
  workaround (a hidden line series of the totals with labels above) is left for later.

## Blank values named (R5.1)

A blank value was a category with no name under its bar, a legend entry with no text, an empty
cross-tab heading, and slicers left it out, so a viewer could neither see nor pick the rows
with no branch.

- **One blank**: a null, an empty text and text of spaces only are the same blank value. Charts,
  cross-tabs and slicers group them under one key, "" (`key`), and a filter value that is blank
  keeps all three (`filtered`). Grouping by the plain text would have made three categories that
  all look empty.
- **Its name** is a word of the report's locale (`LocaleStyle::blank`: "(blank)", "(vide)",
  "(leer)", "(vacío)", "(vuoto)", "(leeg)", "(vazio)"), in brackets so it doesn't read as a
  value. It names the category under its bar or in a pie's legend, the series in the legend, a
  cross-tab's line or column heading, and a slicer's line, and goes into the XLSX chart data as
  written. Picks keep the key "", so a click on "(blank)" filters on the blank value; a text that
  reads "(blank)" stays a value of its own.
- **Listed last** in slicers and cross-tabs, as spreadsheets list it, whatever the sort puts
  first (nulls sort first). Chart categories keep the order the data has them in.
- Group headers of banded reports are left as they are: they write the value, not a name to pick.

## Several value fields as series (R5.1)

Series came from one field's values (sales and rentals of `kind`). Comparing two measures (the
amount and its cost, a budget and its actual) needed them as rows of one field, which data
rarely has.

- **`more_values`**, a list of fields beside `value`: with it, the series are `value` and those
  fields, in that order, each totalled by the chart's one `function` and in its one format, as
  dashboards put several values on one chart. `value` stays a single field, so every older
  report reads unchanged and a chart with one value is written as before.
- **Values or a split, not both**: several values and a split field would make a series per
  value and per field value, which no chart reads well. The values win, the split field is
  ignored, and `report.validate` warns. A pie shows its first value only (a warning too).
- **The legend names the fields and picks nothing**: a click on a series of values has no field
  value to filter on. Bars and points still pick their category, and a filter on the ignored
  split field narrows the rows rather than fading a series.
- Stacked and 100 % work as for split series (cost and margin stack to the price). In XLSX, the
  series are columns headed by their field, with a legend, as for split series.

## Stack totals and faded labels in XLSX (R5.1)

The layout writes each stack's total over it, and a part's total white on its colour or dark
on a faded part. Excel's stacked columns have neither: no label for a whole stack, and one
label style per series.

- **Stack totals**: the chart's table on the "Chart data" sheet gets a column of the stacks'
  totals, headed by the locale's word for a total (`LocaleStyle::total`), and the chart a line
  over that column with no stroke and no markers, its values written above its points, left out
  of the legend. It is how spreadsheet users add stack totals themselves, so the chart stays
  editable. A stack with no part above zero has its total under it (a label of its own), as
  drawn. A stack with parts on both sides has its total at its sum, inside the bars, where the
  layout writes it over the top: a line can only label its own points.
- Only for stacked bars with their values shown, not at 100 % (each total would be 100 %).
- **Faded labels**: when a highlighted chart fades some parts of a series, those points get a
  custom data label, dark; the others keep the series' white one.

## Legends placed at will (R5.1)

Series legends sat above the plot and a pie's on its right, whatever room the chart had: a tall
narrow chart lost lines of plot to a legend of many series, a wide one wasted its side.

- **`legend`**: top, bottom, left, right or none (`"none"`, `LegendPosition::Hidden` in code), on
  bars, lines and pies; absent means the chart's default (above the series, right of a pie), so
  every older report draws as before.
- **Above or below**, entries side by side on at most three lines (and half the chart's height),
  as above today; below, under the categories' names with 1 mm between. **Left or right**, one
  entry per line, top-aligned, at most a third of the chart's width (a pie's at most 45 %, as
  its default legend has), entries that don't fit left out; the plot or pie takes the rest. With
  none, a pie is centred in its box.
- Entries keep their picks wherever they are: a click on one filters on its series or category.
- XLSX charts get the same position (`c:legendPos`), or no legend.
- One layout serves every side (`place_legend`), so a pie's legend and the series' share the
  rules: the pie's default column keeps the place it had beside the pie.

## A line on its own scale (R5.1)

Sales in euros and days rented don't share a scale: drawn on one, the days lie flat along the
bottom. Dashboards draw such a pair as bars with a line over them, read on a second scale.

- **`line`** on a bar or line chart: `{"value": field, "function"?, "format"?}`. The function
  defaults to the chart's; the format to **none** (plain numbers), not to the chart's: a scale of
  its own is for another unit (euros in bars, a count of rentals as a line). Pies draw no line
  (`report.validate` warns).
- **Its scale shares the gridlines**: it takes as many steps as the scale on the left, each of
  1, 2, 2.5 or 5 times a power of ten, starting on a whole number of steps (`aligned_steps`),
  so every value on the right sits on a gridline. It may reach further than the data (0 to 70
  for at most 45) rather than add gridlines of its own. When no such scale holds the line (one
  step on the left, values either side of zero on the right), it takes steps of its own. Without
  a value scale, the line spans its own range (zero included) and no scale is written.
- **Zero is not shared**: the right scale starts at its own round value (zero for counts), so
  the line's zero need not sit on the bars' baseline, as in spreadsheets.
- **Colour and legend**: the colour after the series' (the second for one series); a legend
  appears as soon as there is a line, its entry after the series' — a stroke through a point.
  Every line's entry is now drawn that way, a line chart's series too (its golden snapshots
  changed only there), so that a legend tells bars from lines.
- **Its values make way**: written over its point (under it below zero), they go to the other
  side when a total the category already writes is in the way (a bar's, a stack's part or
  total), and are left out when both are taken. The scale still tells the value.
- **XLSX**: the line is a series of the line chart combined with the bars (the one that already
  carries the stacks' totals), on the secondary axis, its totals in a column after theirs; its
  axis is written in its format, without gridlines, and hidden with the chart's value scale.

## Scatter charts (R5.1)

A scatter shows how two values go together (the amount against the days rented, per item), not
how large they are: each category is a point at two totals.

- **`chart: "scatter"`** with **`x`**: `{"value": field, "function"?, "format"?}`, the same shape
  as a line's (`ChartValue`), totalled over the same rows as `value`. The function defaults to
  the chart's, the format to none (plain numbers). Without `x` a scatter draws nothing and
  `report.validate` warns; it ignores `line` and `more_values` (warned too). `series` splits the
  points (a point per category and series, a colour each, a legend that picks the series).
- **Scales over the values' own range** (`data_steps`): zero is not added, as it is to bars'
  (a bar's length is its value; a point's place is only relative). Round steps of 1, 2, 2.5 or 5
  times a power of ten around the values, a single value getting a tenth of itself either side.
  Steps across are at least 14 mm apart (their values are written side by side), 6 mm up.
  Without a value scale, the points spread over their range with a twentieth of room each side.
- **Captions**: the field up above the scale, the field across under its values at the right,
  because a scatter's two scales are otherwise anonymous.
- **Names beside points, never over one**: when values are shown, each point's category is
  written right of it, else left, above or below, the first place inside the plot that overlaps
  no other point and no text already written; else it is left out (the point stays, and a click
  on it still filters). All points are drawn first, so a name never hides under a later point.
- **Picks and highlighting** as for other charts: a point and its name pick the category; a
  report-level scatter under a filter on its category or series draws every point, the others
  faded.
- **XLSX**: a native scatter chart. The sheet of totals has, for each series, its totals across
  then up; each series' points are round markers in its colour, and their labels are custom
  labels reading the category cells (`='Chart data'!$A$n`), so Excel names each point as the PDF
  does. Excel can't fade one marker of a series without a `c:dPt` per point; highlighting is left
  to the drawn chart. The axes carry the fields' names and formats.
- **`line` and `x` are boxed** (`Option<Box<ChartValue>>`): two inline `ChartValue`s made
  `Content::Chart` too large beside the other variants (clippy's `large_enum_variant`); serde
  reads and writes a box as its content, so files don't change.

## KPI targets from formulas (R5.1)

A tile's target was a number typed in the report. Targets usually live elsewhere: a budget
column, a figure the reader passes in, last year's total plus ten percent.

- **`target` is a number or a formula**: `1000`, or a string `"SUM([budget])"`. One field
  covers the field, the parameter (`PARAM("goal")`) and the computed target, with the formula
  language the report already has, rather than three fields that each cover one. A number keeps
  reading as before (an untagged enum), so files don't change.
- **Worked out as a formula element of its band**: over the rows the tile totals, so a tile in a
  group footer gets its group's target (`COUNTA([item]) * 250`: 250 per rental there). It is
  checked as one too: parse errors refuse the report, unknown fields are errors and undeclared
  parameters warnings, located at the tile's `.target`.
- **A result that isn't a number gives no target**: the tile shows its total without colour or
  share, as without a target. Text that reads as a number counts (a parameter passed on the
  command line without being declared is text).
- **The designer** picks the target's kind (none, number, formula), then a number box or a
  formula field, rather than guessing from what is typed: "1,000" reads as one thousand in
  English and one in French.
- **COUNT counts numbers**, as in spreadsheets; a target per row of text fields needs COUNTA
  (`report.validate` warns when COUNT is given a text field).

## KPI trends and sparklines (R5.1)

A tile said how much in total; dashboards also say how it is going: this month against the last,
and the months before.

- **`trend: {"date": field, "period": "month"}`**: periods of a date field (ISO text, as the data
  sources write dates): day, week (ISO, from Monday), month (the default), quarter, year. The
  tile then shows the **last period's** total, as dashboards' KPI cards do, with the period's name
  beside the caption so that the reader knows which total it is. Its target, when it has one,
  is compared with that total.
- **The change** is the last period against the one just before it in the calendar (not the
  previous one with rows): in percent of it, one decimal under 10 %, written with the word for
  "compared with" and that period's name (`▲ 25% vs Oct 2026`). None when either has no total or
  the one before is 0. Green when it goes the good way (up, or down with `lower_is_better`), red
  otherwise, grey when nothing changed.
- **The arrow is a shape**, a filled triangle, not a ▲ character: the fonts the writers embed or
  name need not have the glyph, and a shape draws the same in PDF, HTML, DOCX and the preview.
- **The sparkline** spans every period from the first with a row to the last, at most 120 (the
  latest), evenly spaced. A period without rows counts and sums 0 (no rentals is a total of
  none), while an average, minimum or maximum has none there and the line breaks. The last point
  is marked in the total's colour.
- **Room**: the change takes a caption line under the total and the sparkline about a fifth of
  the tile above the footer; when the total would fall under 10 pt, the sparkline goes first,
  then the change.
- **Words per language** in `LocaleStyle`: `versus` ("vs", "ggü.", "t.o.v.", "rispetto a"…),
  and the letters before a quarter's and a week's number ("Q"/"T"/"K", "W"/"S"/"KW"); month names
  come from chrono's locales (`nov. 2026`).
- **Not chosen**: comparing with the same period a year before (`vs N-1`), and a trend over a
  date stored as a number (serial dates); both can come as options of `trend`.

## Page width fitted to the content (R5.1)

A dashboard page fitted its height to its bands, but kept the paper's width: two tiles on an A4
page came out 210 mm wide with half of it blank, and a wide chart on A5 ran past the page.

- **The width is the elements' right edge plus the margins**, over every band (page header and
  footer too), `Report::fitted_width_mm`: the margins stay on both sides, as the person set them.
  Without any element, the paper's width. At most 5 m (`MAX_PAGE_MM`, now a model constant
  shared with `Report::validate` and the layout).
- **The left edge doesn't move**: elements are placed from the left margin, and taking away
  the room left of the leftmost one would shift every element of the page. A board that starts
  at 20 mm keeps those 20 mm; moving it is one drag in the designer.
- **Past the paper is not a mistake** on such a page: the "past the right margin" warning is
  only given for pages on paper. A page footer that spans the body (a right-aligned page number
  across 190 mm) keeps the page as wide as the paper, which is what it says.
- **The designer's canvas** draws the paper's body as before (room to place more tiles), wider
  when an element reaches past it. The page's size depends on the data (detail bands repeat), so
  the canvas does not draw it: the size the preview gave the page is written beside the zoom
  ("page 141 × 52 mm"), where it follows each change.

## Slicers as drop-downs and ranges (R5.1)

A list of every value takes the height of a dashboard once a field has more than a handful;
Power BI offers the same slicer as a drop-down, and dates as a range between two days.

- **`display`** on the slicer: `list` (the default, not written, so old files read the same),
  `dropdown`, `range`. One element with three looks rather than three elements: the field, the
  caption and the filter they set are the same.
- **A drop-down** draws one box: the values kept in the slicer's order, the word for "all" in the
  report's language without a filter (`LocaleStyle::all`: "All", "Tout", "Alle"…), or the first
  and how many more ("Annecy +2") when they don't fit, the form the list's "… +N" already uses.
- **A range** draws the two bounds kept in boxes side by side, over a track of every value with
  the part kept in colour and a handle at each end, placed by value (a day's distance, not its
  rank), as a slider is. A field with dates spans their days (a time of day is that day); one
  without, its numbers. Texts that read as neither are left out of the track.
- **Range filters**: `Filter::range { from, to }`, both kept, either open; with values too, both
  must hold. A number is compared with numbers, a date by its day (`to: 2026-03-31` keeps the
  whole of that day), a text that is a number as a number. A blank value, or one the bounds can't
  be compared with, is left out: a range of dates says nothing about rows without one.
  `view.setFilter` takes `from` and `to` (strings or numbers; a bound that reads as neither a
  number nor a date is refused), and `values` became optional: neither values nor bounds removes
  the field's filter, as `"values": []` did. The CLI's `--range FIELD=FROM..TO` is a flag of its
  own: `--filter FIELD=VALUE` keeps a value that may contain "..".
- **Choices travel with the document**: the slicer's frame picks `Pick::choices` (every value with
  its key and text, `range` for a range), so the designer opens them without asking the engine
  for the field's values (named formulas and subreport results included, as the layout computed
  them) and the coming interactive HTML can read them too. The designer's window ticks values
  (`All` clears) or moves two sliders over the values; a slider being dragged filters when let
  go, so a large report doesn't render at every pixel. The whole span is no filter.
- **Short slicers**: a box is a line high with a millimetre around it, less when the slicer is
  short; the track goes when there is no room for it. A first draft drew nothing below 14.6 mm,
  which the golden snapshot showed as a drop-down without its box.

## Tilted category names (R5.1)

Two lines and thinning out left 31 dates on 85 mm as every sixth date, and long item names cut
to "Supercali…": the reader can't tell which bar is which day. Spreadsheets and Power BI tilt
the names instead.

- **The order**: one line when every name fits; two lines when they all fit whole on two, or the
  slots are 10 mm wide (a word too long is shortened there, as before: a chart with room keeps
  its look); else tilted at 45°. Short names that fit level every few categories, as many as
  tilted names would show, stay level (days of the month as numbers read better level).
- **45°, each ending under its category**: a turned line takes `line / sin 45°` across (4.2 mm at
  7 pt), so each slot that wide gets a name, else every other or every few. The end of a name's
  line is centred under its category and the name reads up to it from the lower left, Excel's
  convention, so the reader follows the name to its bar. Names are whole: they take the height
  of the longest name's box, at most 40 % of the chart (a longer one is shortened with "…"), and
  the plot gives that height up, its scale worked out again.
- **The plot moves right for the first name** (at most a quarter of the chart's width), solved
  so that the first name hangs just inside the chart, and the slots are worked out again. A first
  draft shortened the first date to "2026-…" and a lone "…" instead: a name with no room for a
  letter is now left out.
- **`Item::angle`**: degrees counter-clockwise about the top corner on the side the text is
  aligned to (top-right for a chart's names); the box is the text's before it turns. That corner
  is the end of a right-aligned name in every font, so writers place it without measuring the
  text again. A whole turn, or an angle that isn't a number, is no turn (`Item::turn`).
- **Every writer turns**: the PDF pushes a rotation about the corner (the clip turns with the
  text); HTML a CSS `rotate` with `transform-origin` at that corner; the designer an egui galley
  placed so that the corner stays, and a click is turned back about it before the box is tested,
  so a click along a tilted name picks its category. DOCX paragraphs and frames can't turn: a
  turned text is a text box (`wps:wsp`) anchored to the page like the pictures, turned by
  `a:xfrm rot` (clockwise, about its centre), so it is moved by `d − R(d)` (`d` from its centre to
  the corner) for the corner to land where the layout put it. No wrapping, so a name a hair wider
  in Word's font spills out of its box rather than onto a second line. XLSX charts are Excel's
  own, which tilts its names itself.
- **The golden `chart_category_names` changed**: its two charts of 31 dates show every other date
  whole and tilted (the 1st to the 31st, 16 names) instead of every sixth or fifth level; their
  plots are 7.7 mm shorter, so the scale steps by 25 rather than 20 (steps stay 6 mm apart), and
  start further right for the first date (3.6 mm beside the scale, 8.9 mm without one). The line
  chart by item is unchanged (13 mm slots keep two lines). A first draft measured the names' text instead of their box (0.2 mm wider), and
  the snapshot's numbers showed names 0.14 mm below the chart.

## Cross-tabs that grow (R5.1)

A cross-tab fitted its element's height and summed up the rest in a "… N more" line: fine on a
dashboard tile, but a report's cross-tab of customers by quarter must show every customer, as
Crystal Reports' and SSRS's do, page after page.

- **`can_grow`**, the flag text already uses, rather than a new field: it means the same (the
  element takes the room its content needs) and the designer's checkbox is already there, with a
  tooltip of its own for cross-tabs. Off in files, so old reports keep fitting; ticked for the
  cross-tabs the designer inserts, since a report's table shows all its lines (a dashboard's
  tile unticks it).
- **It flows like a subreport**: what lies above or beside it is drawn at the band's top, what
  lies below follows its end (one function, `below_flow`, now serves both). A band flows one
  element: its subreport, else its first cross-tab that grows; another one fits its box, as do
  cross-tabs in page headers and footers, which have no next page to go to.
- **Parts, not blocks**: on each page or column, the column headings, as many lines as fit, and
  a frame of their own, so that a page ends on a closed table. Cutting it into a block per line,
  as subreports are cut, would leave the frame and the rules across the page break. The totals
  line goes with the last line, never alone under the headings: a page that holds every line
  but not the totals gives its last line to the next. A page too short for a line still takes
  one, so that the cross-tab always moves on.
- **10,000 lines at most**, the rest counted in a "… +N" line: a field with a value per row would
  otherwise make a cross-tab of a million lines (20,000 pages).
- **"… +N"** instead of "… N more", as the slicers' lists say it, in every language; "Total" is
  the report language's (`LocaleStyle::total`).
- **Inside a subreport**, a cross-tab that grows is laid out on the subreport's endless page: one
  part, which the parent places whole. Cutting it there too is left for when someone needs it.
- **Computed once**: `crosstab::Table` keeps the lines' and columns' values and each cell's rows
  (only the cells that have some); totals are worked out as each part draws its lines, so a
  fitted cross-tab of many lines totals only those it shows.

## Several values per cell in a cross-tab (R5.1)

A cross-tab totalled one field; reports often want two or three per cell: the amount, the
number of rentals, the average days.

- **One under the other**, as Crystal Reports stacks a cross-tab's summaries by default, rather
  than side by side under a second header line, as Power BI's matrix does. A report page is
  short of width, not of height: side by side, three values over four quarters make twelve
  narrow columns; stacked, the columns keep their width and the cross-tab grows down, which
  `can_grow` already carries across pages. A line's totals (its text lines) never split across
  a page; nor do the totals line's.
- **Named in a column of their own** after the line headings, on every text line, so that a
  line is readable after a page break. A name is its field's for a sum, else its field's and its
  function's word in the report's language: "amount (count)", "jours (moyenne)",
  "amount (Anzahl)". The field stays in the name because a count of a field with blanks counts
  only its filled rows (`return_date (count)` is the returned rentals). Names come from the data
  (a query can alias its columns); naming them by hand is left for when someone asks. A single
  value has no names column, so existing cross-tabs draw exactly as before.
- **`more_values: Vec<ChartValue>`**, the type of a chart's line and a scatter's value across
  (a field, an optional function, an optional format), rather than a new type of the same shape.
  Its absent format means "as the first value" in a cross-tab (the element's format, counts as
  whole numbers), not "plain numbers" as in a chart: values beside an amount are most often
  amounts, and a plain average would print 16 decimals. Absent function: the cross-tab's.
- **8 values at most** (`MAX_CROSSTAB_VALUES`): a warning beyond, the rest left out. A value
  whose field the data lacks is an error in the checks and is left out of the drawing, so that
  the others still show.
- **A count's cell carries no number format** to a spreadsheet: it used to carry the element's
  (a count of rentals came out as "2,00 €" in Excel while the PDF said "2").
- **A light rule** (`#cccccc`, 0.1 mm) between lines when they hold several totals, so the eye
  finds which totals go together; a single value keeps the rules it had.

## Rounding written numbers as spreadsheets do

Formats wrote numbers with `format!("{:.*}")`, which rounds the binary value half to even: a
total of 112.5 with no decimals read "112", an average of 6.25 with one decimal "6.2", a price
of 2.675 with two "2.67". Excel, LibreOffice and Crystal Reports print 113, 6.3 and 2.68, and so
did our own `ROUND` formula: the PDF disagreed with the XLSX export of the same report and with
the formula that people check it with.

- **Half away from zero, on the first 15 significant digits** (`format::rounded`), as Excel and
  `ROUND` (`expr::significant`) do: the 15 digits absorb the binary error of stored values
  (2.675) and of sums and averages (the average of 1 and 1.01 is 1.00499… in binary, written
  1.01). A whole number is written exactly, whatever its digits (an id of 16 digits stays as it
  is); a non-whole number of 16 significant digits or more loses its last ones, as in a
  spreadsheet.
- **Digits, not arithmetic**: the 15 digits come from `format!("{:.14e}")`, and the rounding
  carries over decimal digits, so no multiplication by a power of ten brings back a binary
  error, and no size of number overflows.
- **Everywhere a number is read**: every format and chart scale goes through it; pie shares and a
  KPI tile's share of its target, which had their own `format!`, too. (A pie's share keeps its
  "." whatever the language: writing it in the report's language is another fix.)

## Bookmarks (R5.1)

A dashboard is read through a few views that come back every week ("North", "last quarter",
"long rentals"): Power BI saves them as bookmarks. ReportCraft's views are the viewer's filters,
so a bookmark is a name and filters.

- **In the report file** (`"bookmarks"`), beside the elements: the person who builds a dashboard
  prepares its views, and they travel with it. A file without bookmarks is written as before, and
  an older ReportCraft reads a file with some (it ignores fields it doesn't know): no format
  version change.
- **The filter types moved to the model** (L1), since the report holds them; layout re-exports
  them and keeps what reads them (`range_reads`, `range_keeps`, which were methods), and the engine
  still calls them `ViewFilter`.
- **Applying replaces the viewer's filters**, rather than adding to them: a bookmark is a whole
  view, and one saved without filters is the way back to every row. `--filter` and `--range` after
  `--bookmark` replace its filter on their field, as `view.setFilter` does.
- **Saving changes the report, applying doesn't**: saving is an edit that can be undone (it
  changes the file); applying one is a filter change like a click on a chart, outside undo.
  Saving under a name that exists, whatever its case, replaces that bookmark: that is how a view
  is updated.
- **Names are checked, fields only warned about**: a blank name, two of the same name or more
  than 64 bookmarks refuse the report; a filter on a field the data doesn't have is kept and
  ignored when applied (as `view.setFilter` ignores it), with a warning from `report.validate`,
  since the data a report runs on can change.
- Not done: renaming and reordering (save under the new name, remove the old one), and the
  bookmarks of an HTML export (the next item: filters that work in the exported page).

## Interactive HTML exports (R5.1)

A dashboard exported to HTML is read by people without ReportCraft: its clicks should filter it
as they do in the preview. The page can't lay the report out again itself (no browser build of
the engine yet, and a report's data shouldn't need a server to be read), so it carries the
answers.

- **Every view laid out ahead.** The export lays the report out under the filters it was
  exported with, under each bookmark's, then under each filter a click sets from those; each
  view is a section of the page, the first shown. A few lines of script show the section a
  click names: the page's attributes hold view numbers and element ids, never values, and
  nothing is evaluated. Without script, the first view shows; printing prints the view shown,
  without the bar and the lists.
- **One value at a time**, over the export's or a bookmark's filters: a click on a value shows
  it alone (in place of its field's filter, as a click without Ctrl does in the preview), a
  second click takes it back. Clicks from clicks (two fields) or Ctrl+click (several values)
  would multiply the views; range slicers would need a view per pair of bounds. They stay in the
  designer: a range slicer shows its bounds.
- **A set of filters is laid out once**, however a click reaches it: a click whose filters are a
  bookmark's shows that bookmark (its button lit), and a click that replaces a bookmark's own
  filter shows the page's view of that value (the bookmark is no longer what is shown). A view's
  clicks start from the filters of the view it was first reached from.
- **Caps**: at most 100 views and 1,000 pages over all of them; the views of the export's own
  filters come first, then the bookmarks', then the clicks. A click left over does nothing, and a
  warning counts them. The page grows with its views (a one-page dashboard of 20 views is about
  250 KB).
- **Bounded work on hostile data**: a drop-down offers every value of its field (a million, at
  worst), and a bookmark's filters may hold 32 fields of 1,000 values. Each root's clicks are
  listed once as keys (field and value); only the first 1,000 are followed, each building its
  filters once; where a click goes is kept in a table that the writer reads, and the views keep
  no drop-down lists (the menus hold the lines that have a view). The render's time limit stops
  the rest.
- **Opt-in** (`"interactive": true`, `--interactive`, its own item in the File menu): a plain
  HTML export stays one view, byte for byte as before. It keeps every page, so `pages` is refused
  with it.
- Not done: the views of a dashboard that grows past the caps (a browser build of the engine
  would lay views out on demand), and the keyboard: the bar's buttons take the focus, a chart's
  bar or a drop-down's values don't.

## A band's height dragged on the canvas (R3.2)
- **The grip is the gap below the band**, a strip as wide as the band from its bottom edge down
  (the cursor turns into the up-and-down arrows, the edge lights up). The elements are interacted
  with after it, so an element that touches the band's bottom keeps its own move and resize: the
  edge is grabbed in the few pixels under it.
- **Never shorter than the lowest element**: the height stops at the bottom of the band's lowest
  element (rounded up to the 0.5 mm grid), as banded designers do, so dragging can't leave an
  element hanging into the next band (`report.validate` would warn about it). An empty band
  closes up to nothing. The properties panel still takes any height.
- **While dragging**, the band is drawn at its new height and the bands below follow; the report
  changes once, when the button is let go: one `report.setBand` with `height_mm` only, one undo
  step named "Resize band". The band is then selected, so its panel shows the new height. A
  height the page can't hold is refused by the command and the status line says why.
- Not done: dragging the band's top edge (the label strip selects the band; the band above has
  its own bottom edge).

## Cut, copy, paste and duplicate in the designer (R3.2)
- **A designer action, not an engine command**: copying changes nothing in the report, and a
  paste is `report.addElements` (and a cut `report.removeElement`), so agents and the CLI already
  reach the same edits. Each is one undo step: "Cut element", "Paste element", "Duplicate element".
- **Where a paste goes**: into the selected element's band, else the selected band, else the band
  it was copied from. Into the band it came from it moves 2 mm right and down, so it doesn't hide
  the original, and each paste steps on from the last copy; into another band it keeps its place.
  It is kept inside the band's height when it fits there.
- **The system clipboard** gets the element as JSON, so it can be pasted into another designer
  window (or kept as text). The window turns Ctrl+V into a paste of the system clipboard's text:
  the text copied here pastes the copied element (stepped aside as above), an element's JSON from
  elsewhere is pasted where it was written, any other text pastes the element copied here. Pasted
  text is read only below a cap (a picture at its size cap, in base64, and 1 MB) and only as an
  element; the report then validates it as any other added element.
- **Duplicate** (Ctrl+D) adds the copy beside the original without touching the clipboard.
- Several elements at once: see "Copying several elements" below.

## Arrow keys move the selected element (R3.2)
- One grid step (0.5 mm) per press, 5 mm with Shift, as banded designers do; never past the
  band's top or left edge (the grid's `snap` stops at 0). Down and right it may go past the band,
  as a drag can; `report.validate` warns.
- Each press is one `report.setElement` and one undo step, "Move element", as a drag is: a held
  key makes a step per repeat (the history keeps 100). A press that moves nothing is no step.
- Ctrl, Alt or Cmd with an arrow is left to the window, and the arrows belong to a text box that
  has the keyboard (the same rule as Delete and Ctrl+Z).

## The designer remembers its language (R3.5)
- **Where**: the `language` key of ReportCraft's settings file (`reportcraft/config.toml`,
  craft-settings), in the same `Prefs` as the saved connections: the application has one
  settings file, and one struct describing it keeps its keys in one place. The engine reaches it
  through `Session::saved_language` / `save_language`, so tests use in-memory settings as they do
  for connections.
- **Always written**, empty for the system's language: craft-settings merges its values into the
  file to keep comments and unknown keys, so a key left out (`skip_serializing_if`) would keep its
  old value and "back to the system's" would never stick (a test caught it).
- **Which wins at start**: `--lang`, else the saved choice, else the system's. Only a choice made in
  View ▸ Language is saved, never `--lang` (a one-off). The menu offers "The system's language"
  to forget the choice. The language is set before the designer opens its first report, so its
  first status messages are in it.
- Codes are checked before they are written (letters, digits, `-`, `_`, at most 16): the file is
  TOML and the code ends up in it.

## The PostgreSQL password file (R1.2)
- **libpq's rules, from PostgreSQL's documentation** ("The Password File"): `PGPASSFILE`, else
  `~/.pgpass` (`%APPDATA%\postgresql\pgpass.conf` on Windows); `host:port:database:user:password`,
  `*` for any of the first four, `\` escaping `:` and `\` (an escaped `\*` is a star), `#`
  comments, the first matching line wins; a Unix socket or no host is `localhost`, the database
  defaults to the user's name. Written in Rust in `crates/postgres/src/pgpass.rs`: the driver
  (tokio-postgres) doesn't read the file.
- **Order**: the connection string's password, then `PGPASSWORD`, then the file, as libpq. A saved
  connection's kept password is part of its connection string, so it wins too.
- **Permissions**: on Unix a file that group or others may read is ignored, as libpq does. libpq
  prints a warning; here the reason is added to the connection's error when the connection then
  fails, so the person sees why the password was missing. The reason names the file, never its
  contents.
- **Hostile input**: at most 1 MB is read; a folder or a device is not read. With several hosts in
  the connection string, the first host and port choose the line (the driver takes one password).
- Verified against a throwaway server with `scram-sha-256`: no file, a 0600 file, a 0644 file,
  `PGPASSWORD` over a wrong file, a wrong password in the file.

## GIF pictures (R2.4)
- **The `gif` crate** (pure Rust, MIT/Apache, already in the dependency tree through Krilla's
  decoders), without its default `color_quant` feature: ReportCraft only reads GIFs. Its memory
  limit is set to the picture cap's RGBA size, so a small file can't ask for a huge frame.
- **The first frame** is what a page shows: paper doesn't animate, and Crystal-style reports and
  spreadsheets show the first frame too. It is drawn where it sits on the GIF's logical screen
  (`sniff` reads the screen's size), the rest of the screen transparent.
- **Writers**: PDF embeds the file through Krilla's own GIF support, DOCX and XLSX get a PNG
  converted once (as for JPEG and WebP), HTML keeps the file in a `data:image/gif` URI (a browser
  would animate it: the export shows the file as it is).

## Several elements selected at once (R3.2)
- **How**: Shift or Ctrl+click adds an element to the selection or takes it out; a rectangle
  dragged over the canvas's background selects every element it touches (with Shift or Ctrl, it
  adds them); a click on the background clears the selection. "Touches" rather than "lies
  inside": elements are often wider than they look (a right-aligned amount), and a rectangle
  that has to enclose them whole is harder to draw.
- **What a selection of several does**: a drag of one of them moves them all, each in its own
  band (moving into another band stays a single element's move); the arrow keys and Delete act
  on all. Each is one engine command and one undo step: `report.setElements` (several elements
  replaced at once) and `report.removeElements` (indexes as they are before any goes), both
  validated as one edit, all or nothing, at most 4,096 items. The CLI and MCP reach them too.
- **The panel** still edits one element: the last one clicked, which it names, with the count.
  Resizing and copy and paste stay with one element for now (the handle shows only on a
  selection of one).
- **Indexes**: the designer keeps the others selected only for the report revision they were
  chosen at. Any other edit (an undo, a paste) may have shifted indexes, so the selection falls
  back to the last clicked element rather than pointing at the wrong ones; moves of the selection
  re-select the same elements.
- Next: align and distribute (they are `report.setElements` too), copy and paste of several.

## Lining up and spacing out the selection (R3.2)
- **Commands of their own**: `report.alignElements` and `report.distributeElements`, rather than
  the designer working positions out and sending `report.setElements`: the CLI, the MCP server and
  the control channel line elements up as the menu does (AGENTS.md rule 14), and the arithmetic is
  tested without a window. Each is one edit, validated whole, one undo step.
- **What they line up with**: the selection's outer edges (the leftmost left edge, the rightmost
  right edge, the middle between them), not one chosen element. The result doesn't depend on the
  order of the clicks, and needs no "first" element. Lining up with the last clicked one is left
  as an option for later.
- **Bands**: left, centre and right compare positions across bands, which share the page's width;
  top, middle and bottom are measured from each element's own band's top, so a label in the page
  header and a field in the detail can sit at the same height in their bands. As with a drag,
  nothing stops an element from ending below its band's bottom.
- **Spacing out** keeps the selection's outer edges and gives equal gaps between neighbours, taken
  in the order of their centres (a wide element that starts early but reaches far doesn't jump the
  queue). Elements too wide together for positive gaps overlap by equal amounts where they can,
  each kept within the selection's outer edges (and never past its band's left or top edge).
  Spacing out takes three elements at least, lining up two.
- **Positions** are rounded to the thousandth of a millimetre and not snapped to the grid: snapping
  a lined-up right edge would move the left one off it, and the file shouldn't keep
  `3.0000000000000004`.

## Copying several elements (R3.2)
- **`report.addElements`** adds several elements in one edit and one undo step, all or nothing, as
  `report.setElements` and `report.removeElements` change and remove them; it answers each one's
  band and index, so the designer selects the copies. The designer pastes one element with it too.
- **A band too low for them grows** (`grow_bands`), in the same step, when elements come from
  another band or window: a new report's bands have no height, and copies squeezed to their top
  would print one over the other, rows included. In the band they came from, it stays as it is.
- **Which band**: elements copied from one band follow the rule for one element (the band the
  person is in, else the one they came from). Copied from several bands, each goes back into its
  own, whatever is selected: a heading and its column piled into one band would be no use. A band
  the report doesn't have (another window's third group) gives way to the selected band, or the
  detail band; the paste isn't refused for it.
- **The arrangement is kept**: the copies that share a band step aside, and up from the band's
  bottom, by one common distance. Each kept inside the band on its own would lose the line they
  were on. For the same reason a copy is no longer snapped to the grid: it keeps the place of an
  element lined up off it.
- **Order**: copies are added in the order the band draws them, not in the order of the clicks, so
  a text over a rectangle stays over it.
- **The system clipboard** carries one element as its own JSON, as before, and several as
  `{"elements": [{"band", "element"}]}`. Several large pictures may pass the size a paste reads:
  copying says so, and pasting in the same window still works.
