# Pitfalls

Mistakes already made, and the rule for each. Add one in the same PR when you make a new one.

- **Rust from rustup in `~/.cargo/bin`** may not be on `PATH` in a fresh shell:
  `export PATH="$HOME/.cargo/bin:$PATH"`.
- **Layout units**: the model is in millimetres from the band's corner; `Document` items are in
  millimetres from the page's corner (margins already added). Don't add the margin twice.
- **Live PostgreSQL tests are skipped unless `REPORTCRAFT_TEST_POSTGRES` is set.** Run them against a
  throwaway server, never a real one (they create and drop the `rc_live` schema):
  `initdb -D /tmp/pg -U rc --auth=trust`, then
  `pg_ctl -D /tmp/pg -o "-p 54329 -c unix_socket_directories='' -c listen_addresses=127.0.0.1" start`
  (the socket is disabled because a deep working folder makes its path longer than PostgreSQL's
  107-byte limit), `createdb -h 127.0.0.1 -p 54329 -U rc rc_test`, and
  `REPORTCRAFT_TEST_POSTGRES="host=127.0.0.1 port=54329 user=rc dbname=rc_test" cargo test -p reportcraft-postgres`.
  The same variable runs `cargo test -p reportcraft-engine --test odoo_live` (an imported QWeb
  template reading Odoo-shaped tables): it creates the schema `rc_odoo_live` and the role
  `rc_odoo_reader`, so it too needs a throwaway server, and `sslmode=disable` when the server has
  no TLS.
- **Live SQL Server tests are skipped unless `REPORTCRAFT_TEST_SQLSERVER` is set.** Same rule: a
  throwaway server only (they drop and create the `rc_live` database and create the
  `rc_live_reader` login), for example a container:
  `podman run -d --name rc-mssql -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD=… -p 127.0.0.1:14339:1433 mcr.microsoft.com/mssql/server:2022-latest`,
  then `REPORTCRAFT_TEST_SQLSERVER="Server=tcp:127.0.0.1,14339;User Id=sa;Password=…;TrustServerCertificate=true" cargo test -p reportcraft-sqlserver`.
- **`std::time::Instant::now` is refused by clippy** (it traps on wasm). Native-only crates on
  tokio use `tokio::time::Instant`; others read the clock off wasm with the lint allowed at the call.
- **egui's built-in fonts lack many symbols**: `✕` (U+2715) and other dingbats are drawn as an
  empty box. Use characters from Latin-1 or common punctuation (`×`, `·`, `…`), and check a new
  symbol on a screenshot (`reportcraft --control PORT`, then `reportcraft-cli send PORT ui.screenshot '{"path": "x.ppm"}'`).
- **docx-rs `Paragraph::h_space`/`v_space` write `w:h_space`/`w:v_space`**, which Word doesn't
  know (the schema says `w:hSpace`/`w:vSpace`): leave them unset on frames.
- **docx-rs has no text boxes**: a turned text's box is written as XML in place of a run that
  holds its place (`with_boxes` in `docx.rs`), before `behind_text`, which numbers every
  `wp:docPr` id (Word wants them unique). DrawingML turns a shape clockwise about its centre, in
  60 000ths of a degree; `Item::angle` turns counter-clockwise about a corner. WordCraft draws
  turned text boxes: check them with `wordcraft-cli render`.
- **GridCraft's picture of an XLSX chart is not Excel's**: it draws a pie in its own colours
  (ignoring `c:dPt`), leaves out the shares on the wedges and draws data labels in their default
  colour; it also draws a line series with no stroke (`a:ln` `a:noFill`, the stack totals' line)
  and keeps a deleted legend entry (`c:legendEntry` `c:delete`). Check a chart's
  `xl/charts/chartN.xml` (colours, `c:dLbls`, ranges) as well as its picture, and say Excel wasn't
  checked.
- **The designer's properties panel scrolls**: in a test window (1400 × 900) it shows only its
  top rows, so `painted_texts` misses the rows below (a chart's legend, its title). Check the
  panel's rows with `panel_texts`, which draws the panel alone.
- **A line's legend entry is drawn like the line**: a 0.5 mm stroke through a 1.2 mm point. A
  test counting a chart's segments or points must leave the legend out (its items pick the
  series, or nothing for a value series and a chart's line), or it counts the swatches too.
- **`Content` is one enum for every element**: a field added to a variant counts against every
  element's size. A new optional struct on `Content::Chart` goes in a `Box` (clippy's
  `large_enum_variant` fails the gate otherwise); serde doesn't see the box.
- **`format!("{:.2}", n)` rounds the binary value half to even**: 2.5 → "2", 6.25 → "6.2",
  2.675 (stored as 2.67499…) → "2.67", where a spreadsheet, the PDF reader's expectation and our
  own `ROUND` give 3, 6.3 and 2.68. Never write a number people read with a precision in
  `format!`: go through `format::write` (or `format::rounded`, `format::scale`). Geometry (mm in
  HTML and SVG) may use `format!`.
