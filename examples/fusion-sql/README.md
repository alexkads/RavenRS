# Raven Fusion SQL

Run SQL against **Oracle Fusion Cloud** from a native desktop window, on macOS and
Windows, built with [RavenRS](../..). No browser extension, no JDBC, no Java — and **no
account or e-mail**: the app talks straight to the customer's own Fusion environment.

It is a re-creation of the desktop tool *Pi Cube* without the signup gate, and with
per-tab sessions: one query tab per environment, each with its own connection and its own
results, so DEV and PROD stay side by side instead of replacing each other.

## Why another client

Pi Cube runs SQL through BI Publisher, which is the only door a Fusion Cloud database opens
to a normal user. Its installer requires an e-mail account and an OTP on pi-cube.com before
the first query. This app keeps the useful half — the BI Publisher protocol — and drops the
account, the auto-updater and the embedded browser: an Oracle user and a password (or an
SSO token) are all it asks for.

## What it does

| | |
| --- | --- |
| Connections | Any number of Fusion environments, password (HTTP Basic) or SSO bearer token; test the login and install/repair the BI Publisher runner from the same form. |
| Sessions | One **query tab per connection**: `New query` on a connection opens a tab pinned to it, the tab's selector changes it, and each tab keeps its own results. |
| Editor | SQL editor with line numbers, `:bind` prompts, `Format SQL`, and completion from the bundled Fusion index (**27,657 objects / 1.38M columns**) plus the columns of the tables in the current `FROM`. |
| Results | A real data grid: sort, filter, search across columns, and export **Excel, PDF or CSV** with the grid's own Export menu. |
| History and favorites | Every run is kept with connection, rows and duration; favorites are named snippets; both live in one local JSON file. |
| Objects | Search the Fusion object index and insert a name into the editor. |
| Rows | A limit through `ROWNUM` (1000 by default, `settings.max_rows` in `data.json`). |

Only `SELECT` (and `WITH … SELECT`) is accepted: the SQL is opened as a ref cursor inside
BI Publisher, so DML/DDL is rejected before it leaves the app.

## How it works

1. **Install the runner** once per environment: the app uploads `resources/DataViewerTool.xdrz`
   to `/~<user>/DataViewerTool` with `uploadReportObject`. Its data model is what turns a
   parameter into a query:

   ```sql
   DECLARE
     TYPE CurType IS REF CURSOR;
     xdo_cursor CurType;
   BEGIN
     OPEN :xdo_cursor FOR utl_raw.cast_to_varchar2(
       UTL_COMPRESS.lz_uncompress(
         TO_BLOB(utl_encode.base64_decode(UTL_RAW.CAST_TO_RAW(:P_B64_CONTENT)))));
   END;
   ```

2. **Run**: the statement becomes `SELECT * FROM (<sql>\n) WHERE ROWNUM <= <max>`, gzipped,
   base64-encoded and sent as `P_B64_CONTENT` to `runReport` on
   `/~<user>/DataViewerTool/v1/csv.xdo` (SOAP `PublicReportWSSService`).

3. **Read**: `ns2:reportBytes` is base64 of the pipe-delimited CSV the report renders
   (`xdo.cfg` sets `csv-delimiter` to `|`); the app parses it into the grid.

Login is `validateLogin`; the same SOAP endpoint accepts Basic auth or a bearer token from
`/fscmUI/HedTokenGenerationServlet?response_type=code`.

## Run it

Requirements: Rust 1.88+ and a Fusion user whose BI Publisher role can run reports (the
runner upload needs BI Administrator or equivalent).

```bash
cargo run --manifest-path examples/fusion-sql/Cargo.toml --release
```

### See the interface without an Oracle account

```bash
cargo run --manifest-path examples/fusion-sql/Cargo.toml -- --demo
```

`--demo` opens the window with two made-up connections, pinned objects, history and a
14-row result, using a store in the system temp folder. Nothing is written to your real
`data.json`, and the query cannot reach a server until you add a real connection.

macOS and Windows get the same native window (RavenRS draws with wgpu/winit; there is no
webview). Linux builds too, though it has not been tried as much.

### First query

1. **Manage connections → Add connection**: name, the Oracle Cloud base URL
   (`https://tenant.fa.us2.oraclecloud.com`, no `/xmlpserver`), user, password. For SSO,
   choose *Use an SSO bearer token* and paste the JSON page from the SSO servlet.
2. **Test connection**; then **Install runner**. The second step needs the BI Administrator
   role and takes a few seconds.
3. **New query** (pick the environment), type a statement and press **Run query**.
4. Use the grid toolbar to filter, sort and **Export**.

There are sample statements in [`samples.sql`](samples.sql).

## Where the data lives

One JSON file per user, with the connections (and their passwords or tokens), history and
favorites:

* macOS: `~/Library/Application Support/Raven Fusion SQL/data.json`
* Windows: `%APPDATA%\Raven Fusion SQL\data.json`

On macOS and Linux the file is created with mode `0600`. Pi Cube kept the same secrets in a
local SQLite database, so this is not a step down; use a dedicated Fusion account if the
machine is shared.

## Tests

```bash
cargo test --manifest-path examples/fusion-sql/Cargo.toml
```

They cover the SQL splitter and bind replacement, the gzip+base64 payload, the CSV parser,
the SOAP request body and fault mapping, the history file and the schema index.

## Limits

* **SELECT only**, by construction of the BI Publisher data model.
* **SSO** by pasting the servlet's JSON/token; there is no embedded browser, so MFA is
  finished in your normal browser.
* **No catalog browser, report migration or auto-update** yet. The reporting side of Pi Cube
  is a separate product; this app is the SQL editor.
* The Fusion object index and `DataViewerTool.xdrz` come from Pi Cube 0.3.3. The code here is
  MIT/Apache-2.0 like the rest of RavenRS; review Pi Cube's terms before redistributing the
  bundled data.

## Provenance

The protocol was recovered from `Pi+CubeSetup.exe` 0.3.3 (NSIS → PyInstaller → Python 3.13):
`app/oracle/service.py` documents the SOAP calls, `app/sql_editor/*` the execution flow, and
`codemirror/schema.min.json` plus `DataViewerTool.xdrz` are the data artifacts reproduced
here. See the sibling VS Code project's reverse-engineering notes for the full analysis.
