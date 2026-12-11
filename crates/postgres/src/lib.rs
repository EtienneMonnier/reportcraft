//! ReportCraft PostgreSQL source (L3, native only): reads rows with one query and describes the
//! database's schema, read-only.
//!
//! Every query runs inside a `READ ONLY` transaction that is rolled back at the end, with a
//! statement timeout. The query must prepare as a single statement and is read through a cursor
//! (`DECLARE … CURSOR FOR`), which only accepts `SELECT` and `VALUES`, in batches up to the row
//! cap, so a large result is never loaded whole. Values come back as text and are converted by
//! column type. The connection string is never written to errors or logs: it may hold a password.
//! A raised `Cancel` flag cancels the running statement on the server; rows and their memory are
//! capped.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::str::FromStr;
use std::time::Duration;

use postgres::error::SqlState;
use postgres::types::{ToSql, Type};
mod pgpass;
mod tls;

/// The connection string the driver understands (`verify-full` and `verify-ca` become `require`)
/// and the TLS connector a source uses for `conninfo` (`None` for `sslmode=disable`), for tools
/// that open their own client the same way (test setups).
pub fn client_parts(conninfo: &str) -> Result<(String, Option<tokio_postgres_rustls::MakeRustlsConnect>)> {
    let (prepared, verify) = tls::prepare(conninfo);
    let config = Config::from_str(&prepared).map_err(|_| Error::Invalid("the PostgreSQL connection string is not valid".into()))?;
    let connector = if config.get_ssl_mode() == postgres::config::SslMode::Disable { None } else { Some(tls::connector(verify)?) };
    Ok((prepared, connector))
}

use postgres::{Client, Config, NoTls, SimpleQueryMessage, Transaction};
use reportcraft_core::{Cancel, Column, Error, FieldType, Result, RowSet, Value, limits};
use reportcraft_data::{BindValue, ColumnInfo, DataSource, ForeignKey, Schema, SchemaSource, Table, TableKind};

/// How long a query may run by default.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_QUERY_LEN: usize = 1024 * 1024;
const MAX_TABLES: usize = 10_000;
/// Rows fetched from the cursor per round trip.
const BATCH: usize = 1_000;
const CURSOR: &str = "reportcraft_rows";
/// How often a running query looks at its cancel flag.
const WATCH_INTERVAL: Duration = Duration::from_millis(50);

/// A query over one PostgreSQL database.
#[derive(Clone)]
pub struct PostgresSource {
    /// libpq-style connection string or `postgresql://` URL. Never printed.
    conninfo: String,
    query: String,
    binds: Vec<BindValue>,
    timeout: Duration,
    cancel: Cancel,
    max_bytes: usize,
}

impl std::fmt::Debug for PostgresSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresSource")
            .field("query", &self.query)
            .field("binds", &self.binds.len())
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl PostgresSource {
    pub fn new(conninfo: impl Into<String>, query: impl Into<String>) -> Self {
        Self {
            conninfo: conninfo.into(),
            query: query.into(),
            binds: Vec::new(),
            timeout: DEFAULT_TIMEOUT,
            cancel: Cancel::default(),
            max_bytes: limits::DEFAULT_DATA_BYTES,
        }
    }

    /// Cancels the running statement on the server when `cancel` is raised (from another thread).
    pub fn with_cancel(mut self, cancel: Cancel) -> Self {
        self.cancel = cancel;
        self
    }

    /// Stops reading once the rows take about this much memory (at most `limits::MAX_DATA_BYTES`).
    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes.min(limits::MAX_DATA_BYTES);
        self
    }

    /// Values for the query's `$1`, `$2`… placeholders, sent as text (see `reportcraft_data::bind`,
    /// whose PostgreSQL placeholders cast them to their type). Values are never printed.
    pub fn with_binds(mut self, binds: Vec<BindValue>) -> Self {
        self.binds = binds;
        self
    }

    /// A source for schema discovery and previews only (no report query).
    pub fn database(conninfo: impl Into<String>) -> Self {
        Self::new(conninfo, "")
    }

    /// Cancels the query once it has run this long.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Where the source connects, for logs and listings: `user@host:port/database`, never the
    /// password or any other option. `PostgreSQL` when the connection string isn't valid.
    pub fn target(&self) -> String {
        let Ok(config) = Config::from_str(&self.conninfo) else { return "PostgreSQL".to_owned() };
        let hosts: Vec<String> = config
            .get_hosts()
            .iter()
            .map(|h| match h {
                postgres::config::Host::Tcp(name) => name.clone(),
                #[cfg(unix)]
                postgres::config::Host::Unix(path) => path.display().to_string(),
            })
            .collect();
        let host = if hosts.is_empty() { "localhost".to_owned() } else { hosts.join(",") };
        let port = config.get_ports().first().copied().unwrap_or(5432);
        let user = config.get_user().map(|u| format!("{u}@")).unwrap_or_default();
        format!("{user}{host}:{port}/{}", config.get_dbname().unwrap_or(""))
    }

    /// The TLS connector this connection uses, `None` for `sslmode=disable`.
    fn tls(&self) -> Result<Option<tokio_postgres_rustls::MakeRustlsConnect>> {
        let (conninfo, verify) = tls::prepare(&self.conninfo);
        let config = Config::from_str(&conninfo).map_err(|_| Error::Invalid("the PostgreSQL connection string is not valid".into()))?;
        if config.get_ssl_mode() == postgres::config::SslMode::Disable { Ok(None) } else { tls::connector(verify).map(Some) }
    }

    fn connect(&self) -> Result<Client> {
        let (conninfo, _) = tls::prepare(&self.conninfo);
        let mut config = Config::from_str(&conninfo).map_err(|_| Error::Invalid("the PostgreSQL connection string is not valid".into()))?;
        config.application_name("ReportCraft");
        // Like libpq: a password left out of the connection string may come from PGPASSWORD, so it
        // needn't appear on a command line, else from the password file (~/.pgpass, PGPASSFILE).
        let mut ignored = None;
        if config.get_password().is_none() {
            if let Ok(password) = std::env::var("PGPASSWORD") {
                config.password(password);
            } else {
                match password_file(&config) {
                    pgpass::Lookup::Found(password) => {
                        config.password(password);
                    }
                    pgpass::Lookup::Ignored(why) => ignored = Some(why),
                    pgpass::Lookup::None => {}
                }
            }
        }
        if config.get_connect_timeout().is_none() {
            config.connect_timeout(CONNECT_TIMEOUT);
        }
        let connected = match self.tls()? {
            Some(tls) => config.connect(tls),
            None => config.connect(NoTls),
        };
        connected.map_err(|e| {
            // A password file left unread may be why: say so.
            let note = ignored.map(|why| format!(" ({why})")).unwrap_or_default();
            Error::Io(format!("cannot connect to PostgreSQL: {}{note}", message(&e)))
        })
    }

    /// Runs `work` in a read-only transaction while a watcher cancels the running statement on the
    /// server as soon as the cancel flag is raised.
    fn watched(&self, client: &mut Client, work: impl FnOnce(&mut Transaction<'_>) -> Result<RowSet>) -> Result<RowSet> {
        let token = client.cancel_token();
        let done = std::sync::atomic::AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    if self.cancel.is_cancelled() {
                        // Best effort: if the request can't reach the server, the time limit still applies.
                        let _ = match self.tls() {
                            Ok(Some(tls)) => token.cancel_query(tls),
                            _ => token.cancel_query(NoTls),
                        };
                        return;
                    }
                    std::thread::sleep(WATCH_INTERVAL);
                }
            });
            let result = self.begin(client).and_then(|mut tx| work(&mut tx));
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            result
        });
        // A cancelled statement reports `QUERY_CANCELED`, like a time limit: say which it was.
        result.map_err(|e| if self.cancel.is_cancelled() { Error::Cancelled("the query was stopped on request".into()) } else { e })
    }

    /// A read-only transaction with the time limit set; dropping it rolls back.
    fn begin<'c>(&self, client: &'c mut Client) -> Result<Transaction<'c>> {
        let mut tx = client.build_transaction().read_only(true).start().map_err(|e| query_error(&e))?;
        let ms = self.timeout.as_millis().clamp(1, 3_600_000);
        tx.batch_execute(&format!("SET LOCAL statement_timeout = {ms}; SET LOCAL lock_timeout = {ms}")).map_err(|e| query_error(&e))?;
        Ok(tx)
    }
}

/// The password file's password for the connection `config` describes (its first host and port).
fn password_file(config: &Config) -> pgpass::Lookup {
    let (Some(path), Some(user)) = (pgpass::path(), config.get_user()) else { return pgpass::Lookup::None };
    let host = match config.get_hosts().first() {
        Some(postgres::config::Host::Tcp(name)) => Some(name.as_str()),
        _ => None,
    };
    let target = pgpass::Target {
        host: pgpass::host_name(host),
        port: config.get_ports().first().copied().unwrap_or(5432),
        // libpq's default database is the user's name.
        database: config.get_dbname().unwrap_or(user),
        user,
    };
    pgpass::lookup(&path, &target)
}

/// The server's message when there is one, without connection details.
fn message(e: &postgres::Error) -> String {
    if let Some(db) = e.as_db_error() {
        return db.message().to_owned();
    }
    // The cause says what went wrong (a TLS handshake: which certificate check failed).
    let mut text = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        text = format!("{text}: {s}");
        source = s.source();
    }
    if text.contains("certificate") {
        text.push_str(" (sslmode=verify-full needs a certificate from an authority this system trusts, naming the server; sslmode=require encrypts without checking)");
    }
    text
}

fn query_error(e: &postgres::Error) -> Error {
    match e.code() {
        Some(c) if *c == SqlState::QUERY_CANCELED => Error::TooLarge("the query ran past its time limit and was cancelled".into()),
        Some(c) if *c == SqlState::READ_ONLY_SQL_TRANSACTION => Error::Invalid("only queries that read data are allowed (SELECT, WITH …)".into()),
        Some(c) if *c == SqlState::INSUFFICIENT_PRIVILEGE => Error::Invalid(format!("not allowed: {}", message(e))),
        _ => Error::Invalid(format!("query: {}", message(e))),
    }
}

fn field_type(t: &Type) -> FieldType {
    match *t {
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => FieldType::Integer,
        Type::FLOAT4 | Type::FLOAT8 | Type::NUMERIC => FieldType::Number,
        Type::BOOL => FieldType::Bool,
        _ => FieldType::Text,
    }
}

/// A value in PostgreSQL's text format, read as its column's type; anything that doesn't fit
/// (`NaN`, `Infinity`, out-of-range numbers) stays text.
fn to_value(raw: Option<&str>, t: FieldType) -> Value {
    let Some(raw) = raw else { return Value::Null };
    match t {
        FieldType::Integer => raw.parse().map_or_else(|_| Value::Text(raw.to_owned()), Value::Int),
        FieldType::Number => raw.parse::<f64>().ok().filter(|n| n.is_finite()).map_or_else(|| Value::Text(raw.to_owned()), Value::Number),
        FieldType::Bool => match raw {
            "t" => Value::Bool(true),
            "f" => Value::Bool(false),
            other => Value::Text(other.to_owned()),
        },
        FieldType::Text => picture(raw).unwrap_or_else(|| Value::Text(raw.to_owned())),
    }
}

/// A `bytea` value (hex text, `\x…`) holding a picture (PNG, JPEG, WebP or GIF), as a `data:` URI an image
/// element can show. Only values that start like a picture are decoded.
fn picture(raw: &str) -> Option<Value> {
    let hex = raw.strip_prefix("\\x")?;
    if !(hex.starts_with("89504e47") || hex.starts_with("ffd8")) || hex.len() / 2 > reportcraft_core::limits::MAX_IMAGE_BYTES {
        return None;
    }
    let bytes: Option<Vec<u8>> = hex.as_bytes().chunks(2).map(|p| std::str::from_utf8(p).ok().and_then(|p| u8::from_str_radix(p, 16).ok())).collect();
    reportcraft_core::image::blob_value(&bytes?)
}

/// Runs one read-only statement through a cursor and collects up to `max_rows` rows.
fn run(tx: &mut Transaction<'_>, sql: &str, binds: &[BindValue], max_rows: usize, max_bytes: usize, cancel: &Cancel) -> Result<RowSet> {
    if sql.trim().is_empty() {
        return Err(Error::Invalid("the query is empty".into()));
    }
    let stmt = tx.prepare(sql).map_err(|e| query_error(&e))?;
    if stmt.columns().is_empty() {
        return Err(Error::Invalid("the query returns no rows to show: only queries that read data are allowed (SELECT, WITH …)".into()));
    }
    if stmt.columns().len() > limits::MAX_COLUMNS {
        return Err(Error::TooLarge(format!("more than {} columns", limits::MAX_COLUMNS)));
    }
    let columns: Vec<Column> = stmt.columns().iter().map(|c| Column { name: c.name().to_owned(), field_type: field_type(c.type_()) }).collect();
    if stmt.params().len() != binds.len() {
        return Err(Error::Invalid(format!(
            "the query has {} placeholder(s) but {} value(s): name report parameters as `:name`",
            stmt.params().len(),
            binds.len()
        )));
    }
    let texts: Vec<Option<String>> = binds.iter().map(BindValue::as_text).collect();
    let params: Vec<&(dyn ToSql + Sync)> = texts.iter().map(|t| t as &(dyn ToSql + Sync)).collect();
    tx.execute(&format!("DECLARE {CURSOR} NO SCROLL CURSOR FOR {sql}"), &params).map_err(|e| query_error(&e))?;
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut bytes = 0usize;
    while rows.len() < max_rows {
        cancel.check("the query")?;
        let want = BATCH.min(max_rows - rows.len());
        let mut got = 0usize;
        for msg in tx.simple_query(&format!("FETCH {want} FROM {CURSOR}")).map_err(|e| query_error(&e))? {
            if let SimpleQueryMessage::Row(r) = msg {
                got += 1;
                let row: Vec<Value> = columns.iter().enumerate().map(|(i, c)| to_value(r.get(i), c.field_type)).collect();
                bytes = bytes.saturating_add(std::mem::size_of::<Vec<Value>>() + row.iter().map(Value::size).sum::<usize>());
                if bytes > max_bytes {
                    return Err(Error::TooLarge(format!(
                        "the rows take more than {} MiB after {} rows; narrow the query or raise the memory limit",
                        max_bytes >> 20,
                        rows.len()
                    )));
                }
                rows.push(row);
            }
        }
        if got < want {
            break;
        }
    }
    Ok(RowSet { columns, rows })
}

impl DataSource for PostgresSource {
    fn describe(&self) -> String {
        "PostgreSQL".to_owned()
    }

    fn read(&self, limit: Option<usize>) -> Result<RowSet> {
        if self.query.len() > MAX_QUERY_LEN {
            return Err(Error::TooLarge("query text longer than 1 MiB".into()));
        }
        let max_rows = limit.unwrap_or(limits::MAX_ROWS).min(limits::MAX_ROWS);
        self.cancel.check("the query")?;
        let mut client = self.connect()?;
        self.watched(&mut client, |tx| run(tx, &self.query, &self.binds, max_rows, self.max_bytes, &self.cancel))
    }
}

/// A relation the user may read, with its schema-qualified parts.
struct Relation {
    oid: u32,
    schema: String,
    name: String,
    kind: TableKind,
}

impl Relation {
    /// `name` in the `public` schema, `schema.name` elsewhere.
    fn display(&self) -> String {
        if self.schema == "public" { self.name.clone() } else { format!("{}.{}", self.schema, self.name) }
    }
}

const RELATIONS_SQL: &str = "SELECT c.oid, n.nspname::text, c.relname::text, c.relkind::text
     FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE c.relkind IN ('r', 'v', 'm', 'p', 'f')
       AND n.nspname NOT IN ('pg_catalog', 'information_schema') AND n.nspname NOT LIKE 'pg!_%' ESCAPE '!'
       AND has_table_privilege(c.oid, 'SELECT')
     ORDER BY 2, 3";

const COLUMNS_SQL: &str = "SELECT a.attrelid, a.attname::text, format_type(a.atttypid, a.atttypmod), a.atttypid, NOT a.attnotnull
     FROM pg_attribute a WHERE a.attrelid = ANY($1) AND a.attnum > 0 AND NOT a.attisdropped
     ORDER BY a.attrelid, a.attnum";

const PRIMARY_KEYS_SQL: &str = "SELECT con.conrelid, a.attname::text, k.ord
     FROM pg_constraint con CROSS JOIN LATERAL unnest(con.conkey) WITH ORDINALITY AS k(attnum, ord)
     JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum
     WHERE con.contype = 'p' AND con.conrelid = ANY($1)";

const FOREIGN_KEYS_SQL: &str = "SELECT con.oid, con.conrelid, con.confrelid, a.attname::text, af.attname::text
     FROM pg_constraint con CROSS JOIN LATERAL unnest(con.conkey, con.confkey) WITH ORDINALITY AS k(attnum, fattnum, ord)
     JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum
     JOIN pg_attribute af ON af.attrelid = con.confrelid AND af.attnum = k.fattnum
     WHERE con.contype = 'f' AND con.conrelid = ANY($1)
     ORDER BY con.oid, k.ord";

fn relations(tx: &mut Transaction<'_>) -> Result<Vec<Relation>> {
    let rows = tx.query(RELATIONS_SQL, &[]).map_err(|e| query_error(&e))?;
    if rows.len() > MAX_TABLES {
        return Err(Error::TooLarge(format!("more than {MAX_TABLES} tables and views")));
    }
    rows.iter()
        .map(|r| {
            let kind: String = r.try_get(3).map_err(|e| query_error(&e))?;
            Ok(Relation {
                oid: r.try_get(0).map_err(|e| query_error(&e))?,
                schema: r.try_get(1).map_err(|e| query_error(&e))?,
                name: r.try_get(2).map_err(|e| query_error(&e))?,
                kind: if kind == "v" || kind == "m" { TableKind::View } else { TableKind::Table },
            })
        })
        .collect()
}

impl SchemaSource for PostgresSource {
    fn schema(&self) -> Result<Schema> {
        let mut client = self.connect()?;
        let mut tx = self.begin(&mut client)?;
        let rels = relations(&mut tx)?;
        let oids: Vec<u32> = rels.iter().map(|r| r.oid).collect();
        let index = |oid: u32| rels.iter().position(|r| r.oid == oid);
        let mut tables: Vec<Table> =
            rels.iter().map(|r| Table { name: r.display(), kind: r.kind, columns: Vec::new(), foreign_keys: Vec::new() }).collect();

        for r in tx.query(COLUMNS_SQL, &[&oids]).map_err(|e| query_error(&e))? {
            let rel: u32 = r.try_get(0).map_err(|e| query_error(&e))?;
            let type_oid: u32 = r.try_get(3).map_err(|e| query_error(&e))?;
            let Some(table) = index(rel).and_then(|i| tables.get_mut(i)) else { continue };
            if table.columns.len() >= limits::MAX_COLUMNS {
                return Err(Error::TooLarge(format!("`{}` has more than {} columns", table.name, limits::MAX_COLUMNS)));
            }
            table.columns.push(ColumnInfo {
                name: r.try_get(1).map_err(|e| query_error(&e))?,
                declared_type: r.try_get(2).map_err(|e| query_error(&e))?,
                field_type: Type::from_oid(type_oid).as_ref().map_or(FieldType::Text, field_type),
                nullable: r.try_get(4).map_err(|e| query_error(&e))?,
                primary_key: None,
            });
        }
        for r in tx.query(PRIMARY_KEYS_SQL, &[&oids]).map_err(|e| query_error(&e))? {
            let rel: u32 = r.try_get(0).map_err(|e| query_error(&e))?;
            let column: String = r.try_get(1).map_err(|e| query_error(&e))?;
            let position: i64 = r.try_get(2).map_err(|e| query_error(&e))?;
            if let Some(c) = index(rel).and_then(|i| tables.get_mut(i)).and_then(|t| t.columns.iter_mut().find(|c| c.name == column)) {
                c.primary_key = u32::try_from(position).ok();
            }
        }
        let mut last: Option<u32> = None;
        for r in tx.query(FOREIGN_KEYS_SQL, &[&oids]).map_err(|e| query_error(&e))? {
            let constraint: u32 = r.try_get(0).map_err(|e| query_error(&e))?;
            let rel: u32 = r.try_get(1).map_err(|e| query_error(&e))?;
            let target: u32 = r.try_get(2).map_err(|e| query_error(&e))?;
            let from: String = r.try_get(3).map_err(|e| query_error(&e))?;
            let to: String = r.try_get(4).map_err(|e| query_error(&e))?;
            // A key to a table the user cannot read is kept (the relationship is part of the schema) but
            // its target is shown only by number, not by name.
            let target_name = match index(target).and_then(|i| rels.get(i)) {
                Some(t) => t.display(),
                None => format!("<table {target}>"),
            };
            let Some(table) = index(rel).and_then(|i| tables.get_mut(i)) else { continue };
            match table.foreign_keys.last_mut() {
                Some(fk) if last == Some(constraint) => {
                    fk.columns.push(from);
                    fk.references_columns.push(to);
                }
                _ => table.foreign_keys.push(ForeignKey { columns: vec![from], references_table: target_name, references_columns: vec![to] }),
            }
            last = Some(constraint);
        }
        Ok(Schema { tables })
    }

    fn preview(&self, table: &str, limit: usize) -> Result<RowSet> {
        let mut client = self.connect()?;
        let mut tx = self.begin(&mut client)?;
        let rels = relations(&mut tx)?;
        let rel = rels.iter().find(|r| r.display().eq_ignore_ascii_case(table)).ok_or_else(|| Error::NotFound(format!("table or view `{table}`")))?;
        let limit = limit.min(limits::MAX_ROWS);
        let sql = format!("SELECT * FROM {}.{} LIMIT {limit}", quote_identifier(&rel.schema), quote_identifier(&rel.name));
        run(&mut tx, &sql, &[], limit, self.max_bytes, &self.cancel)
    }
}

/// `"name"` with inner quotes doubled: safe for any identifier.
fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_column_types() {
        assert_eq!(to_value(Some("42"), FieldType::Integer), Value::Int(42));
        assert_eq!(to_value(Some("720.50"), FieldType::Number), Value::Number(720.5));
        assert_eq!(to_value(Some("NaN"), FieldType::Number), Value::Text("NaN".into()));
        assert_eq!(to_value(Some("t"), FieldType::Bool), Value::Bool(true));
        assert_eq!(to_value(None, FieldType::Text), Value::Null);
        // bytea holding a picture (here a JPEG start with a frame header) becomes a data: URI.
        let jpeg = "\\xffd8ffc0000b080002000301011100";
        let Value::Text(uri) = to_value(Some(jpeg), FieldType::Text) else { panic!() };
        assert!(uri.starts_with("data:image/jpeg;base64,/9j/"), "{uri}");
        assert_eq!(to_value(Some("\\x0001"), FieldType::Text), Value::Text("\\x0001".into()));
        assert_eq!(to_value(Some("\\xffd8zz"), FieldType::Text), Value::Text("\\xffd8zz".into()));
        assert_eq!(field_type(&Type::NUMERIC), FieldType::Number);
        assert_eq!(field_type(&Type::DATE), FieldType::Text);
    }

    #[test]
    fn bad_connection_strings_never_echo_their_content() {
        let e = PostgresSource::new("postgresql://u:s3cret@[bad", "SELECT 1").read(None).unwrap_err();
        assert!(!e.to_string().contains("s3cret"), "{e}");
        assert!(!format!("{:?}", PostgresSource::new("password=s3cret", "SELECT 1")).contains("s3cret"));
        let url = PostgresSource::database("postgresql://odoo:s3cret@db.local:5433/rent?sslmode=disable");
        assert_eq!(url.target(), "odoo@db.local:5433/rent");
        assert_eq!(PostgresSource::database("host=h dbname=d password=s3cret").target(), "h:5432/d");
        assert_eq!(PostgresSource::database("not = valid = 's3cret").target(), "PostgreSQL");
    }

    #[test]
    fn identifiers_are_quoted() {
        assert_eq!(quote_identifier(r#"a"b"#), r#""a""b""#);
    }
}
