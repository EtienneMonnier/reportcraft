# ReportCraft

**Reports and dashboards from your data: an open-source, clean-room reporting tool in pure Rust.**
Paginated reports first (lists, invoices, labels, grouped totals), interactive dashboards next
(charts, cross-tabs, KPI tiles, filters). Built to the conventions of the Craft apps (GridCraft,
DeckCraft, WordCraft…), with a CLI and an MCP server.

> Status: **pre-alpha**. Paginated reports from CSV, SQLite, PostgreSQL or SQL Server data, with spreadsheet-style
> formulas, to HTML, PDF, XLSX and DOCX work today. The designer edits and previews them, and
> dashboards are taking shape: charts, cross-tabs, KPI tiles and filter controls on a page fitted to its
> content, filtered by a click in the preview (next steps on the [roadmap](docs/ROADMAP.md)).

![A dashboard: KPI tiles, a filter control, bar, pie and line charts and a cross-tab](docs/screenshots/dashboard.png)

| The designer, its preview filtered on two branches by a click | A paginated report with group totals |
| --- | --- |
| ![The designer with the dashboard's elements on the canvas and the filtered preview on the right](docs/screenshots/designer.png) | ![A report listing rentals by branch with branch totals and a grand total](docs/screenshots/report.png) |

The dashboard and its made-up data are in [`docs/screenshots/`](docs/screenshots/), to try:
`cargo run -p reportcraft -- docs/screenshots/dashboard.rcr.json --data docs/screenshots/dashboard.csv`.

## Try it

```sh
cargo run -p reportcraft                                                # the designer, on the sample
CRAFT_I18N_DIR=$PWD/../craft-i18n cargo run -p reportcraft -- --lang fr   # in French (craft-i18n checkout)
cargo run -p reportcraft-cli -- render --sample rentals --param period="October 2026" --out rentals.html
cargo run -p reportcraft-cli -- render --sample rentals --format pdf --out rentals.pdf
cargo run -p reportcraft-cli -- render --sample rentals --format pdf --pages 2-3 --out part.pdf  # some pages only
cargo run -p reportcraft-cli -- render --sample rentals --format xlsx --out rentals.xlsx  # or docx
cargo run -p reportcraft-cli -- render --sample rentals --format xlsx --data-only --out rows.xlsx  # the detail rows as a spreadsheet table
cargo run -p reportcraft-cli -- sample rentals > rentals.rcr.json      # the report definition
cargo run -p reportcraft-cli -- render rentals.rcr.json --data mydata.csv --out out.html
cargo run -p reportcraft-cli -- render dashboard.rcr.json --data mydata.csv --filter branch=Lyon --filter branch=Annecy --format pdf --out lyon-annecy.pdf  # as a viewer's filters
cargo run -p reportcraft-cli -- render dashboard.rcr.json --data mydata.csv --range date=2026-03-01..2026-06-30 --range amount=100.. --format pdf --out spring.pdf  # rows between two dates or numbers
cargo run -p reportcraft-cli -- render dashboard.rcr.json --data mydata.csv --interactive --out dashboard.html  # clicks on charts, headings and filter controls filter the page
cargo run -p reportcraft-cli -- render rentals.rcr.json --sqlite shop.db --query "SELECT * FROM rental" --out out.html
PGPASSWORD=… cargo run -p reportcraft-cli -- render rentals.rcr.json --postgres "host=db user=report dbname=erp" --query "SELECT …"
SQLCMDPASSWORD=… cargo run -p reportcraft-cli -- render rentals.rcr.json --sqlserver "Server=tcp:db,1433;User Id=report;Database=erp" --query "SELECT …"
cargo run -p reportcraft-cli -- schema --postgres "host=db user=report dbname=erp"  # tables, columns, keys; password from ~/.pgpass
cargo run -p reportcraft-cli -- render sales.rcr.json --out sales.pdf --format pdf  # a report that names its saved connection loads its own data
cargo run -p reportcraft-cli -- render catalogue.rcr.json --connection odoo --query "SELECT …, a.store_fname AS photo …" --pictures ~/.local/share/Odoo/filestore/mydb --format pdf --out catalogue.pdf  # Odoo pictures
cargo run -p reportcraft-cli -- import-qweb report_invoice.xml --out invoice.rcr.json --sample-data invoice.csv  # an Odoo QWeb template
cargo run -p reportcraft-cli -- render invoice.rcr.json --data invoice.csv --format pdf --out invoice.pdf          # previewed on sample rows
cargo run -p reportcraft-cli -- import-qweb report_invoice.xml --connection odoo --model account.move --lang fr_FR --out invoice.rcr.json  # with the queries reading Odoo
cargo run -p reportcraft-cli -- render invoice.rcr.json --param ids=7 --format pdf --out invoice.pdf               # invoice 7, from the database
cargo run -p reportcraft-cli -- validate rentals.rcr.json --data mydata.csv          # errors and warnings
cargo run -p reportcraft-cli -- commands                               # every command
cargo run -p reportcraft-cli -- mcp                                    # MCP server on stdio
```

## Docs

[Specification](docs/specification.md) · [Architecture](docs/architecture.md) · [Status](docs/STATUS.md) · [Roadmap](docs/ROADMAP.md) ·
[Decisions](docs/decisions.md) · [Contributing](CONTRIBUTING.md) · [Rules for agents](AGENTS.md)

## Project status and maintenance

ReportCraft is a personal, non-commercial project, offered to the community as a reporting tool in
the continuity of the ArtCraft suite. Its author may not maintain it for years: contributions,
forks and new maintainers are welcome, and the docs ([AGENTS.md](AGENTS.md),
[decisions](docs/decisions.md), [roadmap](docs/ROADMAP.md)) are written so someone else can take it
over.

## Licence

MIT or Apache-2.0, at your option. Product names mentioned in the documentation are trademarks of
their owners; ReportCraft is not affiliated with them and contains none of their code or assets.
