//! Report layouts: their format, building one from data, checking one and the ready
//! templates. Everything here returns JSON; nothing is written to disk.

mod create;

use std::collections::HashMap;

use ravenrs_criteria::{Criteria, FieldType, Schema, validate};
use ravenrs_report::barcode::Symbology;
use ravenrs_report::chart::ChartKind;
use ravenrs_report::wizard::{self, FieldKind};
use ravenrs_report::{
    Band, Columns, Control, DataSource, DataSourceKind, Group, ParameterKind, RenderOptions, Report,
    ReportEngine, Style, Table, TableRow, TextAlign, mm, samples,
};
use serde_json::{Value, json};

pub use create::{CreateInput, create};

/// Keys of the layout whose text is an expression.
const EXPRESSION_KEYS: [&str; 7] =
    ["expression", "filter", "visible", "argument", "value", "urlExpression", "condition"];

/// The rows of the `list` inside each row of `data`, enough of them to know their fields by.
fn nested_rows(data: &Value, member: Option<&str>, list: &str) -> Vec<Value> {
    wizard::rows_of(data, member)
        .into_iter()
        .flat_map(|row| wizard::rows_of(row, Some(list)))
        .take(200)
        .cloned()
        .collect()
}

/// What expressions in this report may refer to.
fn schema_of(report: &Report, data: Option<&Value>, rows_of: Option<&str>) -> Schema {
    let kind = |k: FieldKind| match k {
        FieldKind::Number => FieldType::Number,
        FieldKind::Date => FieldType::Date,
        FieldKind::Boolean => FieldType::Boolean,
        FieldKind::Text => FieldType::Text,
        _ => FieldType::Any,
    };
    let mut schema = Schema::new();
    if let Some(data) = data {
        let member = report.data_member.as_deref();
        for f in wizard::fields(data, member) {
            if f.kind == FieldKind::Collection {
                let items = Value::Array(nested_rows(data, member, &f.path));
                let rows = wizard::fields(&items, None)
                    .into_iter()
                    .fold(Schema::new(), |s, sub| s.field(&sub.path, kind(sub.kind)));
                schema = schema.collection(&f.path, rows);
                // Inside a detail report the rows are the collection's.
                if rows_of == Some(f.path.as_str()) {
                    for sub in wizard::fields(&items, None) {
                        schema = schema.field(&sub.path, kind(sub.kind));
                    }
                }
            } else {
                schema = schema.field(&f.path, kind(f.kind));
            }
        }
    }
    for c in &report.calculated_fields {
        schema = schema.field(&c.name, FieldType::Any);
    }
    for p in &report.parameters {
        let k = match p.kind {
            ParameterKind::Number => FieldType::Number,
            ParameterKind::Date => FieldType::Date,
            ParameterKind::Boolean => FieldType::Boolean,
            _ => FieldType::Text,
        };
        schema = schema.parameter(&p.name, k);
    }
    schema
}

/// Every expression in the layout, with where it is.
fn expressions(value: &Value, path: &str, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                let here = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                match v {
                    Value::String(text)
                        if EXPRESSION_KEYS.contains(&key.as_str()) && !text.trim().is_empty() =>
                    {
                        // Calculated fields and groups keep their expression as text; data sources do not.
                        if !here.starts_with("dataSources") {
                            out.push((here, text.clone()));
                        }
                    }
                    _ => expressions(v, &here, out),
                }
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                expressions(v, &format!("{path}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// The check of a parsed layout: its expressions, then a render over its data.
fn check_report(report: &Report, data: Option<&Value>, parameters: &HashMap<String, Value>) -> Value {
    let embedded = report.embedded_data();
    let data = data.or(embedded);
    let layout: Value = serde_json::from_str(&report.to_json()).unwrap_or(Value::Null);
    let mut found = Vec::new();
    expressions(&layout, "", &mut found);
    let master = schema_of(report, data, None);
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    for (path, text) in &found {
        // A detail report's expressions read its collection's rows.
        let schema = match path.strip_prefix("detailReports[").and_then(|rest| rest.split(']').next()) {
            Some(i) => {
                let member = i
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| report.detail_reports.get(i))
                    .map(|d| d.data_member.as_str());
                schema_of(report, data, member)
            }
            None => master.clone(),
        };
        match Criteria::parse(text) {
            Err(e) => problems
                .push(json!({ "at": path, "expression": text, "error": e.message, "offset": e.offset })),
            Ok(parsed) => {
                let unknown: Vec<String> =
                    validate(&parsed, &schema).iter().map(ToString::to_string).collect();
                // The sample data may lack a field the real data has, so these only warn.
                if !unknown.is_empty() && data.is_some() {
                    warnings.push(json!({ "at": path, "expression": text, "unknown": unknown }));
                }
            }
        }
    }
    let render = match data {
        Some(data) => {
            let options = RenderOptions { parameters: parameters.clone(), ..RenderOptions::default() };
            let doc = ReportEngine::new().render_with(report, data, &options);
            json!({ "pages": doc.pages.len(), "errors": doc.errors })
        }
        None => json!({ "skipped": "the data comes from outside the layout; pass data to render it" }),
    };
    json!({
        "valid": problems.is_empty() && render["errors"].as_array().is_none_or(Vec::is_empty),
        "expressions_checked": found.len(),
        "problems": problems,
        "warnings": warnings,
        "render": render,
    })
}

/// Checks a layout given as JSON text or as an object.
pub fn check(layout: &Value, data: Option<&Value>, parameters: Option<&Value>) -> Result<Value, String> {
    let text = match layout {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let report = match Report::from_json(&text) {
        Ok(report) => report,
        Err(e) => {
            return Ok(json!({
                "valid": false,
                "json_error": { "message": e.to_string(), "line": e.line(), "column": e.column() },
            }));
        }
    };
    let parameters: HashMap<String, Value> = match parameters {
        Some(Value::Object(map)) => map.clone().into_iter().collect(),
        Some(_) => return Err("parameters must be an object of name and value".into()),
        None => HashMap::new(),
    };
    let mut answer = check_report(&report, data, &parameters);
    answer["name"] = json!(report.name);
    Ok(answer)
}

/// A ready layout: its name, what it shows and how it is made.
type Template = (&'static str, &'static str, fn() -> Report);

/// The ready layouts, or the layout of one.
pub fn templates(name: Option<&str>) -> Result<Value, String> {
    let list: [Template; 4] = [
        ("invoice", "Issuer, customer, items as master-detail, totals and notes.", samples::invoice),
        (
            "sales_by_region",
            "Nested groups with subtotals, zebra rows, conditional highlight and a minimum value parameter.",
            || samples::sales_by_region(20),
        ),
        ("sales_dashboard", "Area, bar and doughnut charts over the same orders.", samples::sales_dashboard),
        ("customer_list", "Grouped by initial, with a check box.", samples::customer_list),
    ];
    match name {
        None => Ok(json!({
            "templates": list.iter().map(|(n, d, _)| json!({ "name": n, "description": d })).collect::<Vec<_>>(),
        })),
        Some(wanted) => {
            let (n, d, make) = list
                .iter()
                .find(|(n, _, _)| n.eq_ignore_ascii_case(wanted))
                .ok_or_else(|| format!("unknown template '{wanted}': use invoice, sales_by_region, sales_dashboard or customer_list"))?;
            let layout: Value = serde_json::from_str(&make().to_json()).map_err(|e| e.to_string())?;
            Ok(
                json!({ "name": n, "description": d, "file_name": format!("{n}.rvreport.json"), "layout": layout }),
            )
        }
    }
}

/// The layout format, with examples made by the report library itself.
pub fn format() -> Value {
    let to = |c: Control| serde_json::to_value(c).unwrap_or(Value::Null);
    let controls = json!({
        "label": to(Control::label("Total").at(0.0, 0.0, 120.0, 18.0).style(Style::new().bold().align(TextAlign::Right))),
        "field": to(Control::field("[Quantity] * [UnitPrice]").format("C2").at(0.0, 0.0, 120.0, 18.0)),
        "checkBox": to(Control::check_box("[Paid]", "Paid").at(0.0, 0.0, 100.0, 18.0)),
        "table": to(Control::table(Table::new().row(TableRow::new(18.0).text(120.0, "Customer").field(80.0, "[Total]", Some("N2"))))),
        "picture": to(Control::picture("").at(0.0, 0.0, 100.0, 60.0)),
        "barcode": to(Control::barcode(Symbology::Code128, "[Sku]").at(0.0, 0.0, 160.0, 50.0)),
        "chart": to(Control::chart(ChartKind::Bar, "[Region]", "[Quantity] * [UnitPrice]").at(0.0, 0.0, 320.0, 180.0)),
        "line": to(Control::line().at(0.0, 0.0, 200.0, 4.0)),
        "rectangle": to(Control::rect(4.0).at(0.0, 0.0, 120.0, 40.0)),
        "link": to(Control::link("Open", "https://example.com").at(0.0, 0.0, 120.0, 18.0)),
        "bookmark": to(Control::bookmark("[Region]", 0).at(0.0, 0.0, 120.0, 12.0)),
    });
    let example = Report::new("Orders")
        .culture("en-US")
        .data_source(DataSource {
            name: "Orders".into(),
            kind: DataSourceKind::Json {
                data: json!([
                    { "Region": "North", "Customer": "Ana", "Quantity": 2, "UnitPrice": 10.5, "Paid": true },
                    { "Region": "South", "Customer": "Bruno", "Quantity": 1, "UnitPrice": 99.0, "Paid": false }
                ]),
            },
        })
        .calculated("Total", "[Quantity] * [UnitPrice]")
        .parameter("MinTotal", ParameterKind::Number, json!(0))
        .filter("[Total] >= ?MinTotal")
        .report_header(Band::new(30.0).control(Control::label("Orders").at(0.0, 0.0, 300.0, 24.0).style(Style::new().font_size(16.0).bold())))
        .group(
            Group::new("[Region]")
                .header(Band::new(20.0).control(Control::field("[Region]").at(0.0, 0.0, 200.0, 18.0).style(Style::new().bold())))
                .footer(Band::new(20.0).control(Control::field("Sum([Total])").format("C2").at(400.0, 0.0, 120.0, 18.0))),
        )
        .detail(
            Band::new(18.0)
                .control(Control::field("[Customer]").at(0.0, 0.0, 200.0, 18.0))
                .control(Control::field("[Total]").format("C2").at(400.0, 0.0, 120.0, 18.0)),
        )
        .page_footer(Band::new(16.0).control(
            Control::field("FormatString('Page {0} of {1}', PageNumber(), PageCount())").at(0.0, 0.0, 200.0, 14.0),
        ));
    json!({
        "file": "One JSON file, *.rvreport.json, holds the layout and its data sources. The report server and the report designer read the same file.",
        "units": "Positions and sizes are in points (1/72 inch), relative to the band. A4 portrait leaves about 523 points of width between the margins.",
        "bands": {
            "reportHeader": "Once, at the start.",
            "pageHeader": "At the top of every page.",
            "groups": "A list; each has an expression to group by, an optional header and footer band, and options such as repeatHeader and pageBreakBefore.",
            "detail": "Once per row.",
            "detailReports": "Master-detail: a list with a dataMember naming a list inside each row, and its own header, detail and footer bands.",
            "reportFooter": "Once, at the end; aggregates here cover every row.",
            "pageFooter": "At the bottom of every page.",
        },
        "columns": {
            "what": "Detail rows side by side, as on a sheet of labels: how many across and the room between them, in points. Each is as wide as its share of the width between the margins. Leave it out for one row under the other.",
            "example": serde_json::to_value(Columns::new(3).spaced(mm(2.5), 0.0)).unwrap_or(Value::Null),
        },
        "create": "create_report_layout makes a table, a sheet of labels (columns), a master-detail report (detailReports) or a chart from data, to edit from there.",
        "controls": controls,
        "style": serde_json::to_value(Style::new().font_size(10.0).bold().color("#12151c").background("#f4f5f8").border("bottom", 0.75, "#dadde5").padding(2.0).align(TextAlign::Left)).unwrap_or(Value::Null),
        "data_sources": {
            "json": "Rows embedded in the layout: { \"name\": \"Orders\", \"type\": \"json\", \"data\": [ ... ] }.",
            "url": "JSON the report server fetches when the report runs: { \"name\": \"Orders\", \"type\": \"url\", \"url\": \"https://...{?Year}\", \"headers\": {} }. Secrets belong in the server's configuration.",
            "sql": "A query the report server runs on a named connection: { \"name\": \"Orders\", \"type\": \"sql\", \"connection\": \"erp\", \"query\": \"select ... where year = @Year\" }.",
        },
        "expressions": "Fields are [Name], parameters ?Name, aggregates Sum([Total]), Count() and others. See expression_functions for the functions and validate_expression to check one. Formats are .NET style: C2, N0, P1, dd/MM/yyyy.",
        "example": serde_json::from_str::<Value>(&example.to_json()).unwrap_or(Value::Null),
    })
}
