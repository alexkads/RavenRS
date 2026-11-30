//! BI Publisher client for Oracle Fusion Cloud, reproducing the protocol Pi Cube uses:
//! the SQL travels gzip+base64 in the `P_B64_CONTENT` parameter of a report whose data
//! model opens a ref cursor over it.

use std::fmt;
use std::io::Write;
use std::time::{Duration, Instant};

use base64::Engine as _;
use flate2::Compression;
use flate2::write::GzEncoder;

pub const REPORT_URI: &str = "/xmlpserver/services/PublicReportWSSService";
pub const BIP_FOLDER: &str = "DataViewerTool";
pub const BIP_REPORT_NAME: &str = "v1/csv.xdo";

#[derive(Clone, Debug)]
pub struct Credentials {
    pub host: String,
    pub username: String,
    pub password: Option<String>,
    pub token: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OracleError {
    Auth(String),
    Sql(String),
    Network(String),
    Http(u16, String),
}

impl fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auth(message) | Self::Sql(message) | Self::Network(message) => formatter.write_str(message),
            Self::Http(status, message) => write!(formatter, "HTTP {status}: {message}"),
        }
    }
}

impl std::error::Error for OracleError {}

#[derive(Clone, Debug, Default)]
pub struct SqlResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub elapsed: Duration,
}

/// A client for one Fusion environment.
pub struct OracleClient {
    agent: ureq::Agent,
    credentials: Credentials,
}

impl OracleClient {
    pub fn new(credentials: Credentials) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(240)))
            .http_status_as_error(false)
            .build();
        Self { agent: config.into(), credentials }
    }

    pub fn endpoint(&self) -> String {
        format!("{}{REPORT_URI}", self.credentials.host.trim_end_matches('/'))
    }

    pub fn report_path(&self) -> String {
        format!("/~{}/{BIP_FOLDER}/{BIP_REPORT_NAME}", self.credentials.username)
    }

    fn authorization(&self) -> String {
        if let Some(token) = self.credentials.token.as_deref().filter(|token| !token.is_empty()) {
            return format!("Bearer {token}");
        }
        let password = self.credentials.password.as_deref().unwrap_or("");
        let pair = format!("{}:{password}", self.credentials.username);
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(pair))
    }

    fn post(&self, soap_body: &str) -> Result<(u16, String), OracleError> {
        let envelope = format!(
            "<soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" \
             xmlns:pub=\"http://xmlns.oracle.com/oxp/service/PublicReportService\">\
             <soap:Header/><soap:Body>{soap_body}</soap:Body></soap:Envelope>"
        );
        let mut response = self
            .agent
            .post(&self.endpoint())
            .header("Content-Type", "application/soap+xml;charset=UTF-8")
            .header("Authorization", &self.authorization())
            .send(envelope)
            .map_err(|error| OracleError::Network(format!("Cannot reach {}: {error}", self.endpoint())))?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|error| OracleError::Network(format!("Cannot read the response: {error}")))?;
        Ok((status, text))
    }

    /// Calls `validateLogin`; true when the credentials are accepted.
    pub fn validate_login(&self) -> Result<bool, OracleError> {
        let (status, _) = self.post("<pub:validateLogin/>")?;
        Ok(status == 200)
    }

    /// Runs `sql`, limited to `max_rows`, and returns the decoded pipe-separated result.
    pub fn run_sql(&self, sql: &str, max_rows: u32) -> Result<SqlResult, OracleError> {
        let started = Instant::now();
        let payload = encode_sql(sql, max_rows);
        let body = run_report_body(
            &self.report_path(),
            &[("P_B64_CONTENT", payload.as_str())],
            "csv",
            "en_US",
            "",
            -1,
        );
        let (status, text) = self.post(&body)?;
        if status == 200 {
            let bytes = element_text(&text, "ns2:reportBytes").unwrap_or_default();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(bytes.chars().filter(|character| !character.is_whitespace()).collect::<String>())
                .map_err(|error| OracleError::Sql(format!("Invalid report payload: {error}")))?;
            let csv = String::from_utf8_lossy(&decoded);
            let (columns, rows) = parse_delimited(&csv, b'|');
            return Ok(SqlResult { columns, rows, elapsed: started.elapsed() });
        }
        if status == 401 {
            return Err(OracleError::Auth(
                "Unauthorized access. Check the user and password (or the SSO token).".to_owned(),
            ));
        }
        let fault = element_text(&text, "env:Text").unwrap_or_default();
        Err(OracleError::Sql(map_fault(&fault)))
    }

    /// Installs the bundled `DataViewerTool.xdrz` report in the user's BI Publisher folder.
    pub fn upload_dataviewer_catalog(&self, catalog: &[u8]) -> Result<(), OracleError> {
        let path = format!("/~{}/{BIP_FOLDER}", self.credentials.username);
        // Replace the previous copy, as Pi Cube does before uploading.
        let _ = self.delete_report(&path);
        let encoded = base64::engine::general_purpose::STANDARD.encode(catalog);
        let body = format!(
            "<pub:uploadReportObject>\
             <pub:reportObjectAbsolutePathURL>{}</pub:reportObjectAbsolutePathURL>\
             <pub:objectType>xdrz</pub:objectType>\
             <pub:objectZippedData>{encoded}</pub:objectZippedData>\
             </pub:uploadReportObject>",
            escape_xml(&path)
        );
        let (status, text) = self.post(&body)?;
        if status == 200 {
            return Ok(());
        }
        let detail = element_text(&text, "env:Text").unwrap_or_else(|| self.reason(status));
        Err(OracleError::Http(status, detail))
    }

    pub fn delete_report(&self, path: &str) -> Result<bool, OracleError> {
        let body = format!(
            "<pub:deleteReport><pub:reportAbsolutePath>{}</pub:reportAbsolutePath></pub:deleteReport>",
            escape_xml(path)
        );
        let (status, _) = self.post(&body)?;
        Ok(status == 200)
    }

    fn reason(&self, status: u16) -> String {
        match status {
            401 | 403 => "The login was rejected or lacks the BI Administrator role.".to_owned(),
            _ => "BI Publisher did not accept the request.".to_owned(),
        }
    }
}

/// gzip+base64 of `SELECT * FROM (sql) WHERE ROWNUM <= max`, as the data model expects.
pub fn encode_sql(sql: &str, max_rows: u32) -> String {
    let wrapped = format!("SELECT * FROM ({sql}\n) WHERE ROWNUM <= {}", max_rows.max(1));
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(wrapped.as_bytes()).expect("gzip writes to memory");
    let compressed = encoder.finish().expect("gzip finishes in memory");
    base64::engine::general_purpose::STANDARD.encode(compressed)
}

/// The `runReport` request body.
pub fn run_report_body(
    path: &str,
    params: &[(&str, &str)],
    format: &str,
    locale: &str,
    template: &str,
    chunk: i32,
) -> String {
    let mut parameter_name_values = String::new();
    for (name, value) in params {
        parameter_name_values.push_str(&format!(
            "<pub:item><pub:name>{}</pub:name><pub:values><pub:item>{}</pub:item></pub:values></pub:item>",
            escape_xml(name),
            escape_xml(value)
        ));
    }
    format!(
        "<pub:runReport><pub:reportRequest>\
         <pub:attributeFormat>{}</pub:attributeFormat>\
         <pub:attributeLocale>{}</pub:attributeLocale>\
         <pub:attributeTemplate>{}</pub:attributeTemplate>\
         <pub:parameterNameValues>{parameter_name_values}</pub:parameterNameValues>\
         <pub:reportAbsolutePath>{}</pub:reportAbsolutePath>\
         <pub:sizeOfDataChunkDownload>{chunk}</pub:sizeOfDataChunkDownload>\
         </pub:reportRequest></pub:runReport>",
        escape_xml(format),
        escape_xml(locale),
        escape_xml(template),
        escape_xml(path)
    )
}

pub fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn decode_xml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(position) = rest.find('&') {
        out.push_str(&rest[..position]);
        rest = &rest[position..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(character) => out.push(character),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The text of the first `<tag>…</tag>`, decoding CDATA and entities.
pub fn element_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut search_from = 0usize;
    loop {
        let start = xml[search_from..].find(&open)? + search_from;
        let after_name = start + open.len();
        let boundary = xml.as_bytes().get(after_name).copied();
        if !matches!(boundary, Some(b'>') | Some(b' ') | Some(b'\n') | Some(b'\r') | Some(b'\t')) {
            search_from = after_name;
            continue;
        }
        let content_start = xml[after_name..].find('>')? + after_name + 1;
        let close = format!("</{tag}>");
        let content_end = xml[content_start..].find(&close)? + content_start;
        let raw = xml[content_start..content_end].trim();
        let inner = raw.strip_prefix("<![CDATA[").and_then(|rest| rest.strip_suffix("]]>")).unwrap_or(raw);
        return Some(decode_xml(inner));
    }
}

/// Turns a BI Publisher fault into the kind of message Pi Cube shows.
pub fn map_fault(fault: &str) -> String {
    let trimmed = fault.trim();
    if trimmed.is_empty() {
        return "Unknown error".to_owned();
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("does not have permission to run the report") {
        return "Insufficient privileges: this user needs the BI Administrator role (or equivalent) to run SQL through BI Publisher. Try deleting and re-creating the connection.".to_owned();
    }
    if lower.contains("data model definition not found") {
        return "The DataViewerTool report is missing from the catalog. Re-run \"Install SQL Runner\" for this connection.".to_owned();
    }
    let first = trimmed.lines().find(|line| !line.trim().is_empty()).unwrap_or(trimmed).trim();
    match first.split_once(": ") {
        Some((_, rest)) if rest.trim().len() > 3 => rest.trim().to_owned(),
        _ => first.to_owned(),
    }
}

/// Parses RFC 4180 text with `delimiter`; the first record is the header.
pub fn parse_delimited(text: &str, delimiter: u8) -> (Vec<String>, Vec<Vec<String>>) {
    let text = text.trim_start_matches('\u{feff}');
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());
    let columns: Vec<String> = match reader.headers() {
        Ok(headers) => headers.iter().map(|cell| cell.trim().to_owned()).collect(),
        Err(_) => return (Vec::new(), Vec::new()),
    };
    let mut rows = Vec::new();
    for record in reader.records().flatten() {
        let mut row: Vec<String> = record.iter().map(|cell| cell.to_owned()).collect();
        if row.len() < columns.len() {
            row.resize(columns.len(), String::new());
        }
        row.truncate(columns.len());
        rows.push(row);
    }
    (columns, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_sql_is_gzip_base64_of_the_wrapped_statement() {
        let encoded = encode_sql("select 1 from dual", 10);
        let compressed = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
        let mut decoder = flate2::read::GzDecoder::new(&compressed[..]);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut decoder, &mut text).unwrap();
        assert_eq!(text, "SELECT * FROM (select 1 from dual\n) WHERE ROWNUM <= 10");
    }

    #[test]
    fn parses_pipe_separated_csv_with_quotes_and_newlines() {
        let (columns, rows) = parse_delimited("ID|NAME|NOTE\r\n1|\"a|b\"|\"x\ny\"\r\n2||NULL\r\n", b'|');
        assert_eq!(columns, vec!["ID", "NAME", "NOTE"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], vec!["1", "a|b", "x\ny"]);
        assert_eq!(rows[1], vec!["2", "", "NULL"]);
    }

    #[test]
    fn reads_cdata_and_entities() {
        let xml = "<r><ns2:reportBytes><![CDATA[abc<def>]]></ns2:reportBytes><env:Text>a &amp; b &#65;</env:Text></r>";
        assert_eq!(element_text(xml, "ns2:reportBytes").unwrap(), "abc<def>");
        assert_eq!(element_text(xml, "env:Text").unwrap(), "a & b A");
    }

    #[test]
    fn maps_known_faults() {
        assert!(map_fault("x: does not have permission to run the report").contains("BI Administrator"));
        assert!(map_fault("x: data model definition not found").contains("Install SQL Runner"));
        assert_eq!(map_fault(""), "Unknown error");
    }

    #[test]
    fn builds_the_run_report_request() {
        let body = run_report_body(
            "/~u/DataViewerTool/v1/csv.xdo",
            &[("P_B64_CONTENT", "abc")],
            "csv",
            "en_US",
            "",
            -1,
        );
        assert!(body.contains("<pub:name>P_B64_CONTENT</pub:name>"));
        assert!(body.contains("<pub:values><pub:item>abc</pub:item></pub:values>"));
        assert!(
            body.contains("<pub:reportAbsolutePath>/~u/DataViewerTool/v1/csv.xdo</pub:reportAbsolutePath>")
        );
        assert!(body.contains("<pub:sizeOfDataChunkDownload>-1</pub:sizeOfDataChunkDownload>"));
    }

    #[test]
    fn copies_the_report_path_from_the_username() {
        let client = OracleClient::new(Credentials {
            host: "https://x.oraclecloud.com/".to_owned(),
            username: "user@example.com".to_owned(),
            password: Some("p".to_owned()),
            token: None,
        });
        assert_eq!(client.endpoint(), "https://x.oraclecloud.com/xmlpserver/services/PublicReportWSSService");
        assert_eq!(client.report_path(), "/~user@example.com/DataViewerTool/v1/csv.xdo");
    }
}
