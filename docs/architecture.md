# Architecture

> **Last updated:** 2026-11-01

How ReportCraft is built today. Rules for contributors are in [`AGENTS.md`](../AGENTS.md).

## Workspace and layering

An engine-first Cargo workspace (edition 2024, resolver 3), laid out like the other Crafting Apps.
`cargo xtask layers` enforces the layers; nothing below L6 depends on a UI toolkit.

| Layer | Crate | Job |
|---|---|---|
| L0 | `core` | `Value`, `FieldType`, `Column`, `RowSet`, the shared `Error`, input caps (`limits`), base64, PNG/JPEG recognition (`image`) |
| L0 | `barcode` | Code 128, Code 39, EAN-13, EAN-8, UPC-A, UPC-E and QR code encoders (module grids), written from the public standards |
| L0 | `expr` | Excel-style formulas: parser (length and depth bounded), function catalogue, deterministic evaluator over an `Env` the caller provides |
| L1 | `model` | The report definition (`*.rcr.json`, `format_version`): page setup, parameters, sort, groups, bands, elements |
| L2 | `qweb` | Odoo QWeb report templates (read with `roxmltree`) converted to a report: document loop to a group, line loop to the detail band, HTML flow to positioned elements; sample rows to preview; diagnostics by template line |
| L2 | `data` | `DataSource` and `SchemaSource` traits, schema types; `MemorySource`, `CsvSource` (wasm-safe) |
| L3 | `sqlite` | Read-only SQLite source and schema discovery (native only; implements `DataSource`, `SchemaSource`) |
| L3 | `postgres` | Read-only PostgreSQL source and schema discovery (native only; implements `DataSource`, `SchemaSource`) |
| L3 | `sqlserver` | Read-only SQL Server source and schema discovery in pure Rust (tiberius; native only; implements `DataSource`, `SchemaSource`) |
| L3 | `connections` | Saved connections: definitions through `craft-settings`, passwords in the OS keychain (`keyring`) behind `SecretStore` (native only) |
| L3 | `layout` | Banded layout to `Document` (pages of positioned text), named formulas as computed columns, formula elements; HTML writer; picture decoding for writers that need pixels (`pixels`) |
| L4 | `office` | XLSX (`rust_xlsxwriter`) and DOCX (`docx-rs`) writers over `Document`: lines of text, typed cells, tab stops |
| L4 | `pdf` | PDF writer over `Document` through craft-libs' `craft-pdf` (Krilla): embedded font subsets, shaped text, vector shapes and barcodes |
| L5 | `engine` | `Session`, the command registry (`cmd.rs`), built-in samples |
| L6 | `mcp` | MCP server over stdio (hand-written JSON-RPC), one tool per command |
| L6 | `ui-egui` | The designer: banded canvas, live preview of the rendered pages, menus; every action an engine command; file dialogs through the `Dialogs` trait |
| L7 | `apps/reportcraft` | The desktop app (eframe, wgpu, the suite's egui fork; rfd dialogs; `--screenshot FILE.ppm` for checks) |
| L7 | `apps/reportcraft-cli` | `commands`, `render`, `run`, `sample`, `import-qweb`, `mcp`, `version` |
| — | `xtask` | `ci`, `layers` |

## Data flow

1. Every action is a command: `Session::execute(id, params)`. A panic escaping a command is caught
   and the session restored.
2. A data source reads a `RowSet` (capped by `limits::MAX_ROWS`).
3. `layout::layout` sorts rows by the group fields then the sort keys, walks them, and emits bands:
   report header, page header, group headers, detail, group footers, report footer, with the page
   footer at the bottom of each page. A band that doesn't fit moves to the next page. Aggregates
   are computed over the rows of the enclosing group (or the whole report). Page numbers are filled
   in once the page count is known.
4. Writers turn the `Document` into HTML or PDF (today), XLSX or DOCX (roadmap R2.7).

## Report file

JSON, versioned by `format_version` (currently 1). `reportcraft-cli sample rentals` prints a
complete example. Units are millimetres; font sizes are points.
