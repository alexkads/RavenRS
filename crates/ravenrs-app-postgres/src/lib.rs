//! Records in PostgreSQL, as an [`ObjectSpace`](ravenrs_app::ObjectSpace). What every SQL database
//! has in common is in `ravenrs-app-sql`, and this says how PostgreSQL does it.
//!
//! The types of a table that came first are met where they are: a value goes in as what its column
//! asks for, and comes out as what a field can hold.

mod connect;

use std::borrow::Cow;
use std::cell::{Cell as Flag, RefCell};
use std::collections::HashMap;
use std::error::Error;

use bytes::{BufMut, BytesMut};
use postgres::Client;
use postgres::error::{Severity, SqlState};
use postgres::fallible_iterator::FallibleIterator;
use postgres::types::{Format, FromSql, IsNull, Kind, ToSql, Type, to_sql_checked};
use ravenrs_app::{FieldKind, Value};
pub use ravenrs_app_sql::{
    BackupStamp, BrokenReference, MigrationError, MigrationReport, SqlWords, TableCheck, TableMap,
    TenantExport, TenantImport,
};
use ravenrs_app_sql::{SqlBackend, SqlBuilder, SqlCell, SqlDatabase, SqlError, SqlObjectSpace, SqlRows};

use crate::connect::Reopen;
pub use crate::connect::{ConnectError, PostgresOptions, Statements};
use ravenrs_criteria::{DateTime, Dialect};

type Boxed = Box<dyn Error + Sync + Send>;

const SECONDS_A_DAY: i64 = 86_400;
const MICROS: i64 = 1_000_000;

/// PostgreSQL counts from the first day of 2000.
fn its_epoch() -> i64 {
    DateTime::from_ymd(2000, 1, 1).map_or(0, |date| date.days)
}

/// A value on its way in, as what its column asks for.
#[derive(Debug)]
struct Bound<'a>(&'a Value);

fn number_of(value: &Value) -> Result<f64, Boxed> {
    match value {
        Value::Number(number) => Ok(*number),
        Value::Bool(on) => Ok(f64::from(u8::from(*on))),
        Value::Text(text) => Ok(text.trim().parse()?),
        other => Err(format!("{other:?} is not a number").into()),
    }
}

fn date_of(value: &Value) -> Result<DateTime, Boxed> {
    match value {
        Value::Date(moment) => Ok(*moment),
        Value::Text(text) => DateTime::parse(text).ok_or_else(|| format!("{text} is not a date").into()),
        other => Err(format!("{other:?} is not a date").into()),
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Text(text) => text.clone(),
        Value::Date(moment) => moment.to_string(),
        Value::Bool(on) => on.to_string(),
        Value::Number(number) if number.fract() == 0.0 && number.abs() < 9e15 => (*number as i64).to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A number in the form PostgreSQL has for `numeric`: groups of four digits around the point.
/// The digits are those of the shortest text that reads back as the number, so 16.47 goes as
/// 16.47, with as many places as it has.
fn write_numeric(number: f64, out: &mut BytesMut) -> Result<(), Boxed> {
    if !number.is_finite() {
        return Err("a number has to be finite".into());
    }
    let text = number.abs().to_string();
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let whole = whole.trim_start_matches('0');
    let mut groups: Vec<&str> = Vec::new();
    let lead = whole.len() % 4;
    if lead > 0 {
        groups.push(&whole[..lead]);
    }
    groups.extend(whole.as_bytes()[lead..].chunks(4).map(|chunk| std::str::from_utf8(chunk).unwrap_or("0")));
    let weight = groups.len() as i16 - 1;
    let mut digits: Vec<i16> = groups.iter().map(|group| group.parse()).collect::<Result<_, _>>()?;
    let padded = format!("{part:0<width$}", width = part.len().div_ceil(4) * 4);
    for chunk in padded.as_bytes().chunks(4) {
        digits.push(std::str::from_utf8(chunk)?.parse()?);
    }
    out.put_i16(digits.len() as i16);
    out.put_i16(weight);
    out.put_u16(if number < 0.0 { 0x4000 } else { 0 });
    out.put_i16(part.len() as i16);
    for digit in digits {
        out.put_i16(digit);
    }
    Ok(())
}

fn read_numeric(raw: &[u8]) -> Result<f64, Boxed> {
    let word = |at: usize| -> Result<i16, Boxed> {
        let bytes = raw.get(at..at + 2).ok_or("a numeric is cut short")?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    };
    let (count, weight, sign) = (word(0)? as usize, i32::from(word(2)?), word(4)? as u16);
    if sign == 0xC000 {
        return Ok(f64::NAN);
    }
    // Written out as text and read once: adding the groups up as numbers would land beside the
    // value, 16.47 as 16.470000000000002.
    let mut whole = String::new();
    let mut part = String::new();
    for at in 0..count {
        let group = format!("{:04}", word(8 + at * 2)?);
        if (at as i32) <= weight { whole.push_str(&group) } else { part.push_str(&group) }
    }
    for _ in count as i32..=weight {
        whole.push_str("0000");
    }
    // Groups that start after the point leave zeros between it and them.
    let gap = (-weight - 1).max(0) as usize;
    let text = format!(
        "{}{}.{}{part}",
        if sign == 0x4000 { "-" } else { "" },
        if whole.is_empty() { "0" } else { &whole },
        "0000".repeat(gap)
    );
    Ok(text.parse()?)
}

impl ToSql for Bound<'_> {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, Boxed> {
        if matches!(self.0, Value::Null) {
            return Ok(IsNull::Yes);
        }
        match *ty {
            Type::BOOL => {
                let on = match self.0 {
                    Value::Bool(on) => *on,
                    other => number_of(other)? != 0.0,
                };
                out.put_u8(u8::from(on));
            }
            Type::INT2 => out.put_i16(number_of(self.0)? as i16),
            Type::INT4 => out.put_i32(number_of(self.0)? as i32),
            Type::INT8 => out.put_i64(number_of(self.0)? as i64),
            Type::FLOAT4 => out.put_f32(number_of(self.0)? as f32),
            Type::FLOAT8 => out.put_f64(number_of(self.0)?),
            Type::NUMERIC => write_numeric(number_of(self.0)?, out)?,
            Type::DATE => out.put_i32((date_of(self.0)?.days - its_epoch()) as i32),
            Type::TIMESTAMP | Type::TIMESTAMPTZ => {
                let moment = date_of(self.0)?;
                let days = moment.days - its_epoch();
                out.put_i64((days * SECONDS_A_DAY + i64::from(moment.seconds)) * MICROS);
            }
            Type::UUID => {
                let text = text_of(self.0).replace('-', "");
                if text.len() != 32 {
                    return Err("not a uuid".into());
                }
                for at in (0..32).step_by(2) {
                    out.put_u8(u8::from_str_radix(&text[at..at + 2], 16)?);
                }
            }
            _ => out.put_slice(text_of(self.0).as_bytes()),
        }
        Ok(IsNull::No)
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    /// With no type said, the value goes as text, as it would be written in the statement.
    fn encode_format(&self, ty: &Type) -> Format {
        if ty.oid() == 0 { Format::Text } else { Format::Binary }
    }

    to_sql_checked!();
}

/// What a column holds on its way out.
struct Cell(SqlCell);

impl<'a> FromSql<'a> for Cell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Boxed> {
        let cell = match *ty {
            Type::BOOL => SqlCell::Bool(bool::from_sql(ty, raw)?),
            Type::INT2 => SqlCell::Integer(i64::from(i16::from_sql(ty, raw)?)),
            Type::INT4 => SqlCell::Integer(i64::from(i32::from_sql(ty, raw)?)),
            Type::INT8 => SqlCell::Integer(i64::from_sql(ty, raw)?),
            Type::FLOAT4 => SqlCell::Real(f64::from(f32::from_sql(ty, raw)?)),
            Type::FLOAT8 => SqlCell::Real(f64::from_sql(ty, raw)?),
            Type::NUMERIC => {
                let number = read_numeric(raw)?;
                if number.fract() == 0.0 && number.abs() < 9e15 {
                    SqlCell::Integer(number as i64)
                } else {
                    SqlCell::Real(number)
                }
            }
            Type::DATE => {
                let days = i64::from(i32::from_sql(&Type::INT4, raw)?);
                SqlCell::Date(DateTime { days: days + its_epoch(), seconds: 0 })
            }
            Type::TIMESTAMP | Type::TIMESTAMPTZ => {
                let total = i64::from_sql(&Type::INT8, raw)?.div_euclid(MICROS);
                SqlCell::Date(DateTime {
                    days: total.div_euclid(SECONDS_A_DAY) + its_epoch(),
                    seconds: total.rem_euclid(SECONDS_A_DAY) as u32,
                })
            }
            Type::UUID => {
                let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
                let part = |from: usize, to: usize| hex.get(from..to).unwrap_or("");
                SqlCell::Text(format!(
                    "{}-{}-{}-{}-{}",
                    part(0, 8),
                    part(8, 12),
                    part(12, 16),
                    part(16, 20),
                    part(20, 32)
                ))
            }
            // Whatever else has no field to show it, as with a blob in SQLite.
            Type::BYTEA => SqlCell::Null,
            _ => std::str::from_utf8(raw).map_or(SqlCell::Null, |text| SqlCell::Text(text.to_owned())),
        };
        Ok(Self(cell))
    }

    fn from_sql_null(_: &Type) -> Result<Self, Boxed> {
        Ok(Self(SqlCell::Null))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

fn sql_error(error: &postgres::Error) -> SqlError {
    let Some(database) = error.as_db_error() else { return SqlError::other(error) };
    let code = database.code();
    if *code == SqlState::UNIQUE_VIOLATION {
        // "Key (name)=(x) already exists." The value stays out of it.
        let column = database
            .detail()
            .and_then(|detail| detail.strip_prefix("Key ("))
            .and_then(|rest| rest.split(')').next())
            .and_then(|columns| columns.split(", ").next())
            .map(|column| column.trim_matches('"').to_owned());
        return SqlError::Unique(column);
    }
    if *code == SqlState::FOREIGN_KEY_VIOLATION {
        return SqlError::ForeignKey;
    }
    if code.code().starts_with("23") {
        return SqlError::Constraint;
    }
    SqlError::Other(database.message().to_owned())
}

/// A connection to PostgreSQL.
///
/// Made from a [`Client`] you opened, or with [`PostgresBackend::connect`] from the address a
/// database's panel gives. One made from an address is opened again by itself when it dropped
/// while no transaction was open, as a database that went to sleep leaves it. A statement already
/// sent is never sent again, unless it only reads. A `COMMIT` that gets no answer fails with
/// [`SqlError::NoAnswer`], for the server may have kept what it was sent.
pub struct PostgresBackend {
    client: RefCell<Client>,
    statements: RefCell<HashMap<String, postgres::Statement>>,
    mode: Statements,
    reopen: Option<Reopen>,
    in_transaction: Flag<bool>,
}

impl std::fmt::Debug for PostgresBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The address stays out: it has the password.
        f.debug_struct("PostgresBackend").field("statements", &self.mode).finish_non_exhaustive()
    }
}

impl From<Client> for PostgresBackend {
    fn from(client: Client) -> Self {
        Self {
            client: RefCell::new(client),
            statements: RefCell::default(),
            mode: Statements::Prepared,
            reopen: None,
            in_transaction: Flag::new(false),
        }
    }
}

/// Columns, rows and how many rows a statement changed.
type Ran = (Vec<String>, Vec<Vec<SqlCell>>, u64);

/// What the server says when a parameter has no type it can work out, nor any other.
fn unspecified() -> Type {
    Type::new("unknown".to_owned(), 0, Kind::Pseudo, "pg_catalog".to_owned())
}

fn cells_of(row: &postgres::Row) -> Result<Vec<SqlCell>, postgres::Error> {
    (0..row.len()).map(|at| row.try_get::<_, Cell>(at).map(|cell| cell.0)).collect()
}

/// Whether the connection is gone, rather than the statement refused.
fn dropped(error: &postgres::Error, client: &Client) -> bool {
    error.is_closed()
        || client.is_closed()
        || error.code().is_some_and(|code| {
            [SqlState::ADMIN_SHUTDOWN, SqlState::CRASH_SHUTDOWN, SqlState::CANNOT_CONNECT_NOW].contains(code)
        })
}

/// Whether nobody can tell how a `COMMIT` went: the connection is gone with no answer, or the server
/// only said why it was hanging up (`FATAL`), which it may do after keeping everything.
fn unanswered(error: &postgres::Error, client: &Client) -> bool {
    let Some(said) = error.as_db_error() else { return dropped(error, client) };
    match said.parsed_severity() {
        Some(severity) => matches!(severity, Severity::Fatal | Severity::Panic),
        // PgBouncer leaves out the severity that is never translated.
        None => matches!(said.severity(), "FATAL" | "PANIC"),
    }
}

impl PostgresBackend {
    /// Opens a connection from an address such as `postgresql://user:password@host/db?sslmode=require`.
    /// See [`PostgresOptions`] for what TLS and poolers do.
    ///
    /// # Errors
    ///
    /// When the address cannot be read, or the server cannot be reached or refuses.
    pub fn connect(address: &str) -> Result<Self, ConnectError> {
        Self::connect_with(address, PostgresOptions::new())
    }

    /// [`PostgresBackend::connect`], told more than the address says.
    ///
    /// # Errors
    ///
    /// As [`PostgresBackend::connect`], and when a certificate authority cannot be read.
    pub fn connect_with(address: &str, options: PostgresOptions) -> Result<Self, ConnectError> {
        let (reopen, mode) = connect::prepare(address, &options)?;
        let client = reopen.open().map_err(ConnectError::Connect)?;
        Ok(Self { mode, reopen: Some(reopen), ..Self::from(client) })
    }

    /// The same connection, with statements going this way. For a [`Client`] behind a pooler.
    #[must_use]
    pub fn with_statements(mut self, mode: Statements) -> Self {
        self.mode = mode;
        self
    }

    /// How statements go.
    pub fn statement_mode(&self) -> Statements {
        self.mode
    }

    fn statement(&self, sql: &str) -> Result<postgres::Statement, postgres::Error> {
        if let Some(found) = self.statements.borrow().get(sql) {
            return Ok(found.clone());
        }
        let made = self.client.borrow_mut().prepare(sql)?;
        self.statements.borrow_mut().insert(sql.to_owned(), made.clone());
        Ok(made)
    }

    fn prepared(&self, sql: &str, values: &[Value], reads: bool) -> Result<Ran, postgres::Error> {
        let statement = self.statement(sql)?;
        let bound: Vec<Bound<'_>> = values.iter().map(Bound).collect();
        let parameters: Vec<&(dyn ToSql + Sync)> =
            bound.iter().map(|value| value as &(dyn ToSql + Sync)).collect();
        if !reads {
            let changed = self.client.borrow_mut().execute(&statement, &parameters)?;
            return Ok((Vec::new(), Vec::new(), changed));
        }
        let names: Vec<String> = statement.columns().iter().map(|column| column.name().to_owned()).collect();
        let rows = self.client.borrow_mut().query(&statement, &parameters)?;
        let read = rows.iter().map(cells_of).collect::<Result<Vec<_>, _>>()?;
        Ok((names, read, 0))
    }

    /// One round trip, and nothing left on the server: the parameters go as text, and the server
    /// works out their types as it does when it prepares.
    fn unprepared(&self, sql: &str, values: &[Value]) -> Result<Ran, postgres::Error> {
        let bound: Vec<Bound<'_>> = values.iter().map(Bound).collect();
        let mut client = self.client.borrow_mut();
        let mut rows = client
            .query_typed_raw(sql, bound.iter().map(|value| (value as &(dyn ToSql + Sync), unspecified())))?;
        let mut names = Vec::new();
        let mut read = Vec::new();
        while let Some(row) = rows.next()? {
            if names.is_empty() {
                names = row.columns().iter().map(|column| column.name().to_owned()).collect();
            }
            read.push(cells_of(&row)?);
        }
        let changed = rows.rows_affected().unwrap_or(0);
        Ok((names, read, changed))
    }

    fn run(&self, sql: &str, values: &[Value], reads: bool) -> Result<Ran, postgres::Error> {
        match self.mode {
            Statements::Prepared => self.prepared(sql, values, reads),
            Statements::Unprepared => self.unprepared(sql, values),
        }
    }

    /// Opens the connection again when it dropped and no transaction was open on it.
    fn revive(&self) -> Result<(), SqlError> {
        let Some(reopen) = &self.reopen else { return Ok(()) };
        if self.in_transaction.get() || !self.client.borrow().is_closed() {
            return Ok(());
        }
        self.renew(reopen)
    }

    fn renew(&self, reopen: &Reopen) -> Result<(), SqlError> {
        let client = reopen.open().map_err(|error| sql_error(&error))?;
        *self.client.borrow_mut() = client;
        self.statements.borrow_mut().clear();
        Ok(())
    }

    /// Does the work, and once more on a new connection when the old one was gone and doing it
    /// again changes nothing twice.
    fn on_connection<T>(
        &self,
        again: bool,
        work: impl Fn(&Self) -> Result<T, postgres::Error>,
    ) -> Result<T, SqlError> {
        self.revive()?;
        match work(self) {
            Ok(done) => Ok(done),
            Err(error) => match &self.reopen {
                Some(reopen)
                    if again && !self.in_transaction.get() && dropped(&error, &self.client.borrow()) =>
                {
                    self.renew(reopen)?;
                    work(self).map_err(|error| sql_error(&error))
                }
                _ => Err(sql_error(&error)),
            },
        }
    }
}

impl SqlBackend for PostgresBackend {
    fn dialect(&self) -> Dialect {
        Dialect::Postgres
    }

    fn column_type(&self, kind: &FieldKind) -> Cow<'static, str> {
        match kind {
            FieldKind::Integer | FieldKind::Money => "BIGINT".into(),
            // Exact: 16.47 is 16.47 here, and not the binary number nearest to it.
            FieldKind::Decimal(places) => format!("NUMERIC(18, {})", places.min(&18)).into(),
            FieldKind::Boolean => "BOOLEAN".into(),
            _ => "TEXT".into(),
        }
    }

    fn decimal_upgrade(&self, table: &str, column: &str, places: u8) -> Option<String> {
        let (table, column) = (quoted(table), quoted(column));
        let places = places.min(18);
        Some(format!(
            "ALTER TABLE {table} ALTER COLUMN {column} TYPE NUMERIC(18, {places}) \
             USING round({column}::numeric, {places})"
        ))
    }

    fn slot(&self, at: usize) -> String {
        format!("${at}")
    }

    fn offset_only(&self, offset: usize) -> String {
        format!(" OFFSET {offset}")
    }

    fn old_key_text(&self, column: &str) -> String {
        format!("OLD.\"{}\"::text", column.replace('"', "\"\""))
    }

    fn sealed_guard(&self, table: &str, entity: &str, sealed: &str, key: &str) -> Option<String> {
        let quoted = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
        let text = |value: &str| format!("'{}'", value.replace('\'', "''"));
        let (function, trigger) =
            (quoted(&format!("raven_sealed_{table}")), quoted(&format!("raven_sealed_{table}")));
        let refused = text(&format!("{entity}: it is sealed: change it by an amendment"));
        Some(format!(
            "CREATE OR REPLACE FUNCTION {function}() RETURNS trigger LANGUAGE plpgsql AS $guard$ BEGIN \
             IF ({sealed}) AND NOT EXISTS (SELECT 1 FROM {amending} WHERE entity = {entity_text} AND record = {key}) THEN \
             RAISE EXCEPTION USING MESSAGE = {refused}, ERRCODE = '23514'; END IF; \
             IF TG_OP = 'DELETE' THEN RETURN OLD; END IF; RETURN NEW; END $guard$; \
             DROP TRIGGER IF EXISTS {trigger} ON {table}; \
             CREATE TRIGGER {trigger} BEFORE UPDATE OR DELETE ON {table} FOR EACH ROW EXECUTE FUNCTION {function}();",
            amending = ravenrs_app_sql::AMENDING,
            entity_text = text(entity),
            table = quoted(table),
        ))
    }

    fn columns_of(&self, table: &str) -> Result<Vec<String>, SqlError> {
        let sql = "SELECT column_name::text FROM information_schema.columns \
                   WHERE table_schema = current_schema() AND table_name = $1";
        let (_, rows, _) =
            self.on_connection(true, |me| me.run(sql, &[Value::Text(table.to_owned())], true))?;
        Ok(rows
            .into_iter()
            .filter_map(|row| match row.into_iter().next() {
                Some(SqlCell::Text(name)) => Some(name),
                _ => None,
            })
            .collect())
    }

    fn execute(&self, sql: &str, values: &[Value]) -> Result<u64, SqlError> {
        // A write is not sent twice: the first may have landed before the connection dropped.
        self.on_connection(false, |me| me.run(sql, values, false)).map(|(_, _, changed)| changed)
    }

    fn batch(&self, sql: &str) -> Result<(), SqlError> {
        let ends = matches!(sql, "COMMIT" | "ROLLBACK");
        // What changes the schema can leave statements that no longer fit.
        if !ends && sql != "BEGIN" {
            self.statements.borrow_mut().clear();
        }
        if ends {
            // Only on the connection the transaction is on: COMMIT on a new one would find nothing
            // to commit, and say it went well.
            let mut client = self.client.borrow_mut();
            // On a connection known to be gone the COMMIT never leaves, so there is no doubt.
            let leaves = sql == "COMMIT" && !client.is_closed();
            let done = client.batch_execute(sql).map_err(|error| match sql_error(&error) {
                SqlError::Other(why) if leaves && unanswered(&error, &client) => SqlError::NoAnswer(why),
                said => said,
            });
            self.in_transaction.set(false);
            return done;
        }
        // Nothing has happened yet when BEGIN goes, so it can go again on a new connection.
        let done = self.on_connection(sql == "BEGIN", |me| me.client.borrow_mut().batch_execute(sql));
        if sql == "BEGIN" && done.is_ok() {
            self.in_transaction.set(true);
        }
        done
    }

    fn query(&self, sql: &str, values: &[Value]) -> Result<SqlRows, SqlError> {
        let (names, rows, _) = self.on_connection(true, |me| me.run(sql, values, true))?;
        Ok(SqlRows::new(names, rows))
    }
}

/// Records in PostgreSQL. Any number of spaces share its connection.
pub type PostgresDatabase = SqlDatabase<PostgresBackend>;
/// Puts a database together, one entity at a time.
pub type PostgresBuilder = SqlBuilder<PostgresBackend>;
/// A unit of work over a [`PostgresDatabase`]. A commit is one transaction.
pub type PostgresObjectSpace = SqlObjectSpace<PostgresBackend>;

/// The table where [`PostgresAttachmentStore`] keeps files, apart from the records.
const FILES: &str = "ravenrs_app_files";

/// Keeps the content of attached files in PostgreSQL, as `BYTEA` in a table apart from the
/// records, so a document is not text in a field. It has its own connection.
///
/// ```no_run
/// use ravenrs_app::AttachmentStore;
/// use ravenrs_app_postgres::{PostgresAttachmentStore, PostgresBackend};
///
/// let store = PostgresAttachmentStore::new(PostgresBackend::connect("postgresql://localhost/app")?)?;
/// let key = store.put("relatorio.pdf", b"%PDF")?;
/// assert_eq!(store.get(&key)?, Some(b"%PDF".to_vec()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct PostgresAttachmentStore {
    backend: PostgresBackend,
}

impl PostgresAttachmentStore {
    /// A store on this connection, creating where it keeps things if needed.
    ///
    /// # Errors
    ///
    /// When the table cannot be made.
    pub fn new(backend: PostgresBackend) -> Result<Self, ravenrs_app::ModelError> {
        backend
            .batch(&format!(
                "CREATE TABLE IF NOT EXISTS {FILES} (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL, content BYTEA NOT NULL)"
            ))
            .map_err(|e| ravenrs_app::ModelError(e.to_string()))?;
        Ok(Self { backend })
    }
}

impl ravenrs_app::AttachmentStore for PostgresAttachmentStore {
    fn put(&self, name: &str, bytes: &[u8]) -> Result<String, String> {
        let sql = format!("INSERT INTO {FILES} (name, content) VALUES ($1, $2) RETURNING id");
        let row =
            self.backend.client.borrow_mut().query_one(&sql, &[&name, &bytes]).map_err(|e| e.to_string())?;
        let id: i64 = row.get(0);
        Ok(id.to_string())
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let Ok(id) = key.parse::<i64>() else { return Ok(None) };
        let sql = format!("SELECT content FROM {FILES} WHERE id = $1");
        let rows = self.backend.client.borrow_mut().query(&sql, &[&id]).map_err(|e| e.to_string())?;
        Ok(rows.first().map(|row| row.get::<_, Vec<u8>>(0)))
    }

    fn remove(&self, key: &str) -> Result<(), String> {
        let Ok(id) = key.parse::<i64>() else { return Ok(()) };
        let sql = format!("DELETE FROM {FILES} WHERE id = $1");
        self.backend.client.borrow_mut().execute(&sql, &[&id]).map(|_| ()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod numeric_tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn there_and_back(number: f64) -> f64 {
        let mut out = BytesMut::new();
        write_numeric(number, &mut out).unwrap();
        read_numeric(&out).unwrap()
    }

    #[test]
    fn a_numeric_goes_and_comes_back_as_the_same_number() {
        for number in [
            0.0,
            0.1,
            5.49,
            16.47,
            -16.47,
            123_456_789.123_456,
            0.000_001,
            0.000_000_01,
            10_000.0,
            100_000_000.5,
            1_234_567_890_123.46,
        ] {
            assert_eq!(there_and_back(number), number, "{number}");
        }
    }

    #[test]
    fn a_numeric_keeps_the_places_it_has() {
        let mut out = BytesMut::new();
        write_numeric(16.47, &mut out).unwrap();
        // ndigits, weight, sign, dscale, then 16 and 4700.
        assert_eq!(&out[..], &[0, 2, 0, 0, 0, 0, 0, 2, 0, 16, 0x12, 0x5c]);
    }
}
