//! Building a layout from data: a table, a sheet of labels, master-detail or a chart. The
//! bands come from the report library's own wizard and label stocks.

use std::collections::{BTreeMap, HashMap};

use ravenrs_report::chart::ChartKind;
use ravenrs_report::labels::{LabelStock, SheetLayout};
use ravenrs_report::wizard::{self, ColumnWords, FieldInfo, FieldKind, WizardOptions};
use ravenrs_report::{
    Band, Chart, ChartSeries, Control, ControlKind, DataSource, DataSourceKind, DetailReport, PageSettings,
    Report, Style, mm,
};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{check_report, nested_rows};

/// The sheet labels are laid out on, in millimeters.
const SHEET_WIDTH: f32 = 210.0;
const SHEET_HEIGHT: f32 = 297.0;
/// The smallest side of a label, in millimeters.
const SMALLEST_LABEL: f32 = 5.0;
/// The least and the most room a field takes on a label, in points.
const LABEL_LINE: (f32, f32) = (8.0, 20.0);
/// How far the detail rows sit from the left of their master row, in points.
const DETAIL_INDENT: f32 = 16.0;
/// The ground of the detail's column headers and the line under its rows.
const DETAIL_LINE: &str = "#dadde5";
/// The kinds of chart `chart_kind` takes.
const CHART_KINDS: [(&str, ChartKind); 5] = [
    ("bar", ChartKind::Bar),
    ("line", ChartKind::Line),
    ("area", ChartKind::Area),
    ("pie", ChartKind::Pie),
    ("doughnut", ChartKind::Doughnut),
];

/// A field given by name when there is no sample data.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FieldInput {
    /// The path used in expressions, such as `Customer` or `Customer.Name`.
    pub name: String,
    /// text, number, date or boolean. Defaults to text.
    pub kind: Option<String>,
}

/// A field a layout prints.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ColumnInput {
    /// The field it shows.
    pub field: String,
    /// The column's header, a caption made from the field name when absent. On a label, text printed
    /// before the value, none when absent.
    pub caption: Option<String>,
    /// A .NET-style format, such as `C2`, `N0`, `P1` or `dd/MM/yyyy`.
    pub format: Option<String>,
}

/// What a new layout is made of. A parameter that does not apply to the kind is refused.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct CreateInput {
    /// What to make: `table` (the default), `labels`, `master_detail` or `chart`.
    pub kind: Option<String>,
    /// The title printed at the top, also the layout's name. Labels do not print it.
    pub title: String,
    /// Culture of number and date formats, such as `pt-BR` or `en-US`. Defaults to `en-US`.
    pub culture: Option<String>,
    /// Rows of data as a JSON array of objects, embedded in the layout. Its fields are read from it.
    pub data: Option<Value>,
    /// Instead of embedded rows: an address the report server fetches when the report runs. Give `fields` with it.
    pub data_url: Option<String>,
    /// The fields, when there is no `data` to read them from.
    pub fields: Option<Vec<FieldInput>>,
    /// A path to the list of rows inside the data, such as `orders`.
    pub data_member: Option<String>,
    /// The fields printed, in order: columns of a table, columns of the master row in master_detail, or
    /// lines of a label. Defaults to every field that is not a list. Not for chart.
    pub columns: Option<Vec<ColumnInput>>,
    /// Groups rows by this field, with a header and subtotals. For table and master_detail.
    pub group_by: Option<String>,
    /// Number fields that get subtotals and a grand total. For table and master_detail.
    pub totals: Option<Vec<String>>,
    /// Turns the page sideways. More than six columns turn it anyway. Not for labels.
    pub landscape: Option<bool>,
    /// The color of the column headers, as `#rrggbb`. For table and master_detail.
    pub accent: Option<String>,
    /// The name of the data source. Defaults to `Data`.
    pub source_name: Option<String>,
    /// labels: the width of each label, in millimeters. Required.
    pub label_width: Option<f32>,
    /// labels: the height of each label, in millimeters. Required.
    pub label_height: Option<f32>,
    /// labels: how many sit across the A4 sheet. Defaults to as many as fit.
    pub label_columns: Option<u32>,
    /// labels: the margin at the left of the sheet, in millimeters. Centers the labels when absent.
    pub label_margin_left: Option<f32>,
    /// labels: the margin above and below, in millimeters. Centers the labels when absent.
    pub label_margin_top: Option<f32>,
    /// labels: the room between one label and the next across, in millimeters. Defaults to 0.
    pub label_gap_across: Option<f32>,
    /// labels: the room between one line of labels and the next, in millimeters. Defaults to 0.
    pub label_gap_down: Option<f32>,
    /// master_detail: the field that holds the list of detail rows inside each row, such as `items`. Required.
    pub detail_member: Option<String>,
    /// master_detail: the fields of the detail rows, when there is no `data` to read them from.
    pub detail_fields: Option<Vec<FieldInput>>,
    /// master_detail: the columns of the detail, in order. Defaults to every field that is not a list.
    pub detail_columns: Option<Vec<ColumnInput>>,
    /// master_detail: number columns of the detail totaled after the rows of each master.
    pub detail_totals: Option<Vec<String>>,
    /// chart: the field each point is about, such as `region`. Rows with the same value add up. Required.
    pub argument: Option<String>,
    /// chart: the number field charted, such as `total`. Required.
    pub value: Option<String>,
    /// chart: bar (the default), line, area, pie or doughnut.
    pub chart_kind: Option<String>,
}

/// What `kind` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutKind {
    Table,
    Labels,
    MasterDetail,
    Chart,
}

impl LayoutKind {
    const ALL: [Self; 4] = [Self::Table, Self::Labels, Self::MasterDetail, Self::Chart];

    fn name(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Labels => "labels",
            Self::MasterDetail => "master_detail",
            Self::Chart => "chart",
        }
    }

    fn parse(name: Option<&str>) -> Result<Self, String> {
        let Some(name) = name else { return Ok(Self::Table) };
        Self::ALL.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(name.trim())).ok_or_else(|| {
            format!("unknown kind '{name}'; the kinds are: {}", Self::ALL.map(Self::name).join(", "))
        })
    }
}

/// Refuses what was given and the layout would not use.
fn refuse_misplaced(input: &CreateInput, layout: LayoutKind) -> Result<(), String> {
    const TABLES: &[LayoutKind] = &[LayoutKind::Table, LayoutKind::MasterDetail];
    const PAGES: &[LayoutKind] = &[LayoutKind::Table, LayoutKind::MasterDetail, LayoutKind::Chart];
    const ROWS: &[LayoutKind] = &[LayoutKind::Table, LayoutKind::Labels, LayoutKind::MasterDetail];
    const LABELS: &[LayoutKind] = &[LayoutKind::Labels];
    const DETAIL: &[LayoutKind] = &[LayoutKind::MasterDetail];
    const CHART: &[LayoutKind] = &[LayoutKind::Chart];
    let parameters = [
        ("columns", input.columns.is_some(), ROWS),
        ("group_by", input.group_by.is_some(), TABLES),
        ("totals", input.totals.is_some(), TABLES),
        ("landscape", input.landscape == Some(true), PAGES),
        ("accent", input.accent.is_some(), TABLES),
        ("label_width", input.label_width.is_some(), LABELS),
        ("label_height", input.label_height.is_some(), LABELS),
        ("label_columns", input.label_columns.is_some(), LABELS),
        ("label_margin_left", input.label_margin_left.is_some(), LABELS),
        ("label_margin_top", input.label_margin_top.is_some(), LABELS),
        ("label_gap_across", input.label_gap_across.is_some(), LABELS),
        ("label_gap_down", input.label_gap_down.is_some(), LABELS),
        ("detail_member", input.detail_member.is_some(), DETAIL),
        ("detail_fields", input.detail_fields.is_some(), DETAIL),
        ("detail_columns", input.detail_columns.is_some(), DETAIL),
        ("detail_totals", input.detail_totals.is_some(), DETAIL),
        ("argument", input.argument.is_some(), CHART),
        ("value", input.value.is_some(), CHART),
        ("chart_kind", input.chart_kind.is_some(), CHART),
    ];
    for (name, given, kinds) in parameters {
        if given && !kinds.contains(&layout) {
            let kinds: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
            return Err(format!(
                "{name} does not apply to kind '{}', only to: {}",
                layout.name(),
                kinds.join(", ")
            ));
        }
    }
    Ok(())
}

fn kind_of(name: Option<&str>) -> Result<FieldKind, String> {
    match name.unwrap_or("text").to_lowercase().as_str() {
        "text" | "string" => Ok(FieldKind::Text),
        "number" | "decimal" | "integer" => Ok(FieldKind::Number),
        "date" | "datetime" => Ok(FieldKind::Date),
        "boolean" | "bool" => Ok(FieldKind::Boolean),
        other => Err(format!("unknown field kind '{other}': use text, number, date or boolean")),
    }
}

fn given_fields(given: &[FieldInput]) -> Result<Vec<FieldInfo>, String> {
    given.iter().map(|f| Ok(FieldInfo { path: f.name.clone(), kind: kind_of(f.kind.as_deref())? })).collect()
}

/// One row with a plausible value for each field, so the layout has something to preview.
fn sample_row(fields: &[FieldInfo]) -> Value {
    let mut row = serde_json::Map::new();
    for f in fields {
        let value = match f.kind {
            FieldKind::Number => json!(0),
            FieldKind::Date => json!("2026-01-31"),
            FieldKind::Boolean => json!(true),
            _ => json!(wizard::caption(&f.path)),
        };
        row.insert(f.path.clone(), value);
    }
    Value::Array(vec![Value::Object(row)])
}

/// The fields of the rows and where the rows come from.
fn source_of(input: &CreateInput) -> Result<(Vec<FieldInfo>, DataSourceKind), String> {
    let member = input.data_member.as_deref();
    match (&input.data, &input.fields) {
        (Some(data), _) => {
            if !data.is_array() && member.is_none() {
                return Err("data must be an array of rows, or give data_member to point at one".into());
            }
            Ok((wizard::fields(data, member), DataSourceKind::Json { data: data.clone() }))
        }
        (None, Some(given)) => {
            let mut fields = given_fields(given)?;
            let mut sample = sample_row(&fields);
            if let (Some(list), Some(rows)) = (&input.detail_member, &input.detail_fields) {
                sample[0][list.as_str()] = sample_row(&given_fields(rows)?);
                fields.retain(|f| f.path != *list);
                fields.push(FieldInfo { path: list.clone(), kind: FieldKind::Collection });
            }
            let kind = match &input.data_url {
                Some(url) => DataSourceKind::Url { url: url.clone(), headers: BTreeMap::new() },
                None => DataSourceKind::Json { data: sample },
            };
            Ok((fields, kind))
        }
        (None, None) => Err("give data (rows to embed) or fields (with or without data_url)".into()),
    }
}

/// A layout built from `input`, with the check of what came out.
pub fn create(input: &CreateInput) -> Result<Value, String> {
    if input.title.trim().is_empty() {
        return Err("give the report a title".into());
    }
    let kind = LayoutKind::parse(input.kind.as_deref())?;
    refuse_misplaced(input, kind)?;
    let (fields, source) = source_of(input)?;
    if fields.is_empty() {
        return Err("no fields found: the rows must be JSON objects".into());
    }
    let source =
        DataSource { name: input.source_name.clone().unwrap_or_else(|| "Data".into()), kind: source };
    let mut report = match kind {
        LayoutKind::Table => table(input, &fields, source, false)?,
        LayoutKind::Labels => labels(input, &fields, source)?,
        LayoutKind::MasterDetail => master_detail(input, &fields, source)?,
        LayoutKind::Chart => chart(input, &fields, source)?,
    };
    if let Some(member) = &input.data_member {
        report = report.data_member(member);
    }
    let layout: Value = serde_json::from_str(&report.to_json()).map_err(|e| e.to_string())?;
    Ok(json!({
        "file_name": format!("{}.rvreport.json", slug(&input.title)),
        "fields": fields.iter().map(|f| json!({ "name": f.path, "kind": format!("{:?}", f.kind) })).collect::<Vec<_>>(),
        "check": check_report(&report, None, &HashMap::new()),
        "layout": layout,
    }))
}

fn find<'a>(fields: &'a [FieldInfo], name: &str) -> Option<&'a FieldInfo> {
    fields.iter().find(|f| f.path == name)
}

fn unknown(name: &str, fields: &[FieldInfo]) -> String {
    let names: Vec<&str> = fields.iter().map(|f| f.path.as_str()).collect();
    format!("unknown field '{name}'; the fields are: {}", names.join(", "))
}

/// The columns asked for, or every field that is not a list, with what each one says.
fn pick_columns(
    fields: &[FieldInfo],
    given: Option<&[ColumnInput]>,
) -> Result<(Vec<FieldInfo>, Vec<ColumnWords>), String> {
    let Some(given) = given else {
        return Ok(fields
            .iter()
            .filter(|f| f.kind != FieldKind::Collection)
            .map(|f| (f.clone(), ColumnWords::default()))
            .unzip());
    };
    let mut columns = Vec::new();
    let mut words = Vec::new();
    for c in given {
        columns.push(find(fields, &c.field).ok_or_else(|| unknown(&c.field, fields))?.clone());
        words.push(ColumnWords { caption: c.caption.clone(), format: c.format.clone() });
    }
    Ok((columns, words))
}

fn check_totals(totals: &[String], fields: &[FieldInfo]) -> Result<(), String> {
    for t in totals {
        match find(fields, t) {
            Some(f) if f.kind == FieldKind::Number => {}
            Some(_) => return Err(format!("'{t}' is not a number field, so it cannot be totaled")),
            None => return Err(unknown(t, fields)),
        }
    }
    Ok(())
}

/// What the wizard needs to know from `input`, besides the columns.
fn wizard_options(input: &CreateInput, sideways: bool) -> WizardOptions {
    let defaults = WizardOptions::default();
    let page = if sideways || input.landscape == Some(true) {
        PageSettings::a4().landscape()
    } else {
        PageSettings::a4()
    };
    WizardOptions {
        title: input.title.clone(),
        culture: input.culture.clone().unwrap_or_else(|| defaults.culture.clone()),
        page,
        accent: input.accent.clone().unwrap_or_else(|| defaults.accent.clone()),
        ..defaults
    }
}

/// A table of the rows, grouped and totaled as asked.
fn table(
    input: &CreateInput,
    fields: &[FieldInfo],
    source: DataSource,
    sideways: bool,
) -> Result<Report, String> {
    let (columns, words) = pick_columns(fields, input.columns.as_deref())?;
    if let Some(group) = &input.group_by
        && find(fields, group).is_none()
    {
        return Err(unknown(group, fields));
    }
    let totals = input.totals.clone().unwrap_or_default();
    check_totals(&totals, fields)?;
    let options = WizardOptions {
        columns,
        group_by: input.group_by.clone(),
        totals,
        ..wizard_options(input, sideways)
    };
    Ok(wizard::table_report_with(source, &options, &words))
}

/// How many of `size`, `gap` apart, fit in `room`.
fn fitting(room: f32, size: f32, gap: f32) -> u32 {
    // The little more is for sizes that fill the room exactly.
    ((room + gap) / (size + gap) + 0.001).floor().max(0.0) as u32
}

/// The room `count` of `size` take, `gap` apart.
fn taken(count: u32, size: f32, gap: f32) -> f32 {
    count as f32 * size + count.saturating_sub(1) as f32 * gap
}

/// A label per row on sheets of A4, its fields one under the other.
fn labels(input: &CreateInput, fields: &[FieldInfo], source: DataSource) -> Result<Report, String> {
    let (Some(width), Some(height)) = (input.label_width, input.label_height) else {
        return Err("kind 'labels' needs label_width and label_height, in millimeters".into());
    };
    for (name, size) in [("label_width", width), ("label_height", height)] {
        if !size.is_finite() || size < SMALLEST_LABEL {
            return Err(format!("{name} must be at least {SMALLEST_LABEL} mm"));
        }
    }
    for (name, size) in [
        ("label_margin_left", input.label_margin_left),
        ("label_margin_top", input.label_margin_top),
        ("label_gap_across", input.label_gap_across),
        ("label_gap_down", input.label_gap_down),
    ] {
        if size.is_some_and(|size| !size.is_finite() || size < 0.0) {
            return Err(format!("{name} must be zero or more millimeters"));
        }
    }
    let gap_across = input.label_gap_across.unwrap_or(0.0);
    let gap_down = input.label_gap_down.unwrap_or(0.0);

    let room = SHEET_WIDTH - input.label_margin_left.unwrap_or(0.0);
    let fit = fitting(room, width, gap_across);
    if fit == 0 {
        return Err(format!("a label {width} mm wide does not fit the {room} mm an A4 sheet has for it"));
    }
    let across = input.label_columns.unwrap_or(fit);
    if !(1..=fit).contains(&across) {
        return Err(format!(
            "label_columns must be from 1 to {fit}, what fits across an A4 sheet with labels of {width} mm, not {across}"
        ));
    }
    let room = SHEET_HEIGHT - 2.0 * input.label_margin_top.unwrap_or(0.0);
    let down = fitting(room, height, gap_down);
    if down == 0 {
        return Err(format!("a label {height} mm high does not fit the {room} mm an A4 sheet has for it"));
    }
    let used_across = taken(across, width, gap_across);
    let used_down = taken(down, height, gap_down);

    let (columns, words) = pick_columns(fields, input.columns.as_deref())?;
    if columns.is_empty() {
        return Err("a label needs at least one field in columns".into());
    }
    if let Some(list) = columns.iter().find(|c| c.kind == FieldKind::Collection) {
        return Err(format!("'{}' is a list, so it cannot be printed on a label", list.path));
    }

    let stock = LabelStock::a4_sheet(
        "A4",
        across,
        SheetLayout {
            width,
            height,
            top: input.label_margin_top.unwrap_or((SHEET_HEIGHT - used_down) / 2.0),
            side: input.label_margin_left.unwrap_or((SHEET_WIDTH - used_across) / 2.0),
            gap_across,
            gap_down,
        },
    );
    let inset = (stock.width * 0.04).min(stock.height * 0.1).min(mm(2.0));
    let inner = stock.height - 2.0 * inset;
    let line = (inner / columns.len() as f32).min(LABEL_LINE.1);
    if line < LABEL_LINE.0 {
        return Err(format!(
            "{} fields do not fit a label {height} mm high; choose at most {} in columns",
            columns.len(),
            (inner / LABEL_LINE.0).floor()
        ));
    }

    let mut report = stock
        .report(input.title.clone())
        .culture(input.culture.as_deref().unwrap_or("en-US"))
        .data_source(source);
    // Columns share the width between the margins, so the right one takes whatever the labels leave.
    let page = &mut report.page;
    page.margin_right = (page.width - page.margin_left - mm(used_across)).max(0.0);
    // The engine spaces lines only between two columns or more; in one, the gap is part of the row.
    let gap_in_row = if across == 1 { mm(gap_down) } else { 0.0 };
    report.detail.height += gap_in_row;
    // Half a point of slack, so rounding never sends the last line to another sheet.
    page.margin_bottom = (page.height - page.margin_top - mm(used_down) - gap_in_row - 0.5).max(0.0);
    for (i, (field, words)) in columns.iter().zip(&words).enumerate() {
        let mut style = Style::new().font_size((line * 0.62).clamp(5.0, 12.0)).padding(0.0);
        // A long value is cut at the edge instead of hiding half of a second line.
        style.word_wrap = Some(false);
        if i == 0 {
            style = style.bold();
        }
        let mut control = Control::field(format!("[{}]", field.path))
            .at(inset, inset + i as f32 * line, stock.width - 2.0 * inset, line)
            .fixed_height()
            .style(style);
        let format = words.format.as_deref().or(wizard::default_format(field.kind));
        if let Some(format) = label_format(words.caption.as_deref(), format) {
            control = control.format(&format);
        }
        report.detail.controls.push(control);
    }
    Ok(report)
}

/// The format of a value on a label, with its caption before it.
fn label_format(caption: Option<&str>, format: Option<&str>) -> Option<String> {
    let Some(caption) = caption.map(str::trim).filter(|c| !c.is_empty()) else {
        return format.map(str::to_owned);
    };
    let caption = caption.replace('{', "{{").replace('}', "}}");
    let value = match format {
        Some(format) if format.contains('{') => format.to_owned(),
        Some(format) => format!("{{0:{format}}}"),
        None => "{0}".to_owned(),
    };
    Some(format!("{caption}: {value}"))
}

/// A table of the rows, each followed by a table of the list inside it.
fn master_detail(input: &CreateInput, fields: &[FieldInfo], source: DataSource) -> Result<Report, String> {
    let Some(list) = &input.detail_member else {
        return Err("kind 'master_detail' needs detail_member, the field with the list of detail rows".into());
    };
    if input.data.is_none() && input.detail_fields.is_none() {
        return Err("without data, give detail_fields with the fields of the detail rows".into());
    }
    if input.data.is_some() && input.detail_fields.is_some() {
        return Err("detail_fields is for when there is no data: the fields are read from it".into());
    }
    match find(fields, list) {
        Some(f) if f.kind == FieldKind::Collection => {}
        found => {
            let lists: Vec<&str> =
                fields.iter().filter(|f| f.kind == FieldKind::Collection).map(|f| f.path.as_str()).collect();
            let lists = if lists.is_empty() { "none".to_owned() } else { lists.join(", ") };
            let problem = if found.is_some() { "is not a list of rows" } else { "is not a field" };
            return Err(format!("detail_member '{list}' {problem}; the lists in the data are: {lists}"));
        }
    }
    let member = input.data_member.as_deref();
    let (detail_fields, detail_rows) = match (&input.data, &input.detail_fields) {
        (None, Some(given)) => {
            let fields = given_fields(given)?;
            let rows = sample_row(&fields);
            (fields, rows)
        }
        (data, _) => {
            let rows = data.as_ref().map(|data| nested_rows(data, member, list)).unwrap_or_default();
            let rows = Value::Array(rows);
            (wizard::fields(&rows, None), rows)
        }
    };
    if detail_fields.is_empty() {
        return Err(format!("no fields found in '{list}': its rows must be JSON objects"));
    }
    let (columns, words) = pick_columns(&detail_fields, input.detail_columns.as_deref())?;
    let totals = input.detail_totals.clone().unwrap_or_default();
    check_totals(&totals, &detail_fields)?;
    if let Some(missing) = totals.iter().find(|t| find(&columns, t).is_none()) {
        return Err(format!("'{missing}' is in detail_totals but not in detail_columns"));
    }

    // The wizard reads the rows for how many decimals they have, so it gets them out of data_member.
    let rows = match &input.data {
        Some(data) => {
            let rows = wizard::rows_of(data, member).into_iter().take(200).cloned().collect();
            DataSourceKind::Json { data: Value::Array(rows) }
        }
        None => source.kind.clone(),
    };
    let rows = DataSource { name: source.name.clone(), kind: rows };
    let mut report = table(input, fields, rows, columns.len() > 6)?;
    report.data_sources = vec![source];
    // Each master row heads its own table, so it stands out instead of alternating.
    report.detail.odd_style = None;
    report.detail.even_style = None;
    report.detail.keep_with_next = true;
    report.styles.remove("odd");
    report.styles.remove("even");
    if let Some(style) = report.styles.get_mut("td") {
        style.bold = Some(true);
    }

    let defaults = WizardOptions::default();
    let options = WizardOptions {
        culture: report.culture.clone(),
        columns,
        // The subtotal of a group is what a master's detail ends with.
        group_by: Some(list.clone()),
        totals,
        page: PageSettings { margin_left: report.page.margin_left + DETAIL_INDENT, ..report.page },
        accent: DETAIL_LINE.to_owned(),
        on_accent: defaults.ink.clone(),
        ..defaults
    };
    let rows = DataSource { name: String::new(), kind: DataSourceKind::Json { data: detail_rows } };
    let mut inner = wizard::table_report_with(rows, &options, &words);
    for name in ["th", "td", "total"] {
        if let Some(mut style) = inner.styles.remove(name) {
            if name == "td" {
                style = style.border("bottom", 0.5, DETAIL_LINE);
            }
            report.styles.insert(detail_style(name), style);
        }
    }
    let footer = inner.groups.pop().and_then(|group| group.footer);
    let mut detail = DetailReport::new(list)
        .detail(nested_band(inner.detail))
        // With no totals, only some room before the next master.
        .footer(footer.map_or_else(|| Band::new(8.0), nested_band));
    detail.header = inner.page_header.map(nested_band);
    Ok(report.detail_report(detail))
}

/// The name a style of the detail has beside the master's.
fn detail_style(name: &str) -> String {
    format!("detail-{name}")
}

/// A band of a table, moved under a master row with the detail's styles.
fn nested_band(mut band: Band) -> Band {
    band.odd_style = None;
    band.even_style = None;
    for control in &mut band.controls {
        control.x += DETAIL_INDENT;
        if let ControlKind::Table(table) = &mut control.kind {
            for cell in table.rows.iter_mut().flat_map(|row| row.cells.iter_mut()) {
                cell.style_name = cell.style_name.as_deref().map(detail_style);
            }
        }
    }
    band
}

/// A page with one chart of the rows.
fn chart(input: &CreateInput, fields: &[FieldInfo], source: DataSource) -> Result<Report, String> {
    let (Some(argument), Some(value)) = (&input.argument, &input.value) else {
        return Err(
            "kind 'chart' needs argument (the field each point is about) and value (a number field)".into()
        );
    };
    let about = find(fields, argument).ok_or_else(|| unknown(argument, fields))?;
    if about.kind == FieldKind::Collection {
        return Err(format!("'{argument}' is a list, so it cannot be the argument of a chart"));
    }
    if find(fields, value).ok_or_else(|| unknown(value, fields))?.kind != FieldKind::Number {
        return Err(format!("'{value}' is not a number field, so it cannot be charted"));
    }
    let wanted = input.chart_kind.as_deref().unwrap_or("bar");
    let (_, kind) = CHART_KINDS
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted.trim()))
        .ok_or_else(|| {
            let names = CHART_KINDS.map(|(name, _)| name).join(", ");
            format!("unknown chart_kind '{wanted}'; the kinds are: {names}")
        })?;

    // The title, the count of records and the page numbers of a table, with a chart for its rows.
    let mut report = wizard::table_report_with(source, &wizard_options(input, false), &[]);
    report.page_header = None;
    report.detail = Band::default();
    report.styles.clear();
    let page = report.page;
    let width = page.content_width();
    let mut header = report.report_header.take().unwrap_or_default();
    let top = header.height + 12.0;
    let footer = report.page_footer.as_ref().map_or(0.0, |band| band.height);
    let room = page.height - page.margin_top - page.margin_bottom - footer - top;
    let height = (width * 0.6).min(room);
    header.height = top + height;
    let drawn = Chart {
        kind,
        title: wizard::caption(value),
        argument: Some(format!("[{argument}]")),
        series: vec![ChartSeries::new(wizard::caption(value), format!("[{value}]"))],
        // Names such as months keep the order of the data.
        sorted: matches!(about.kind, FieldKind::Number | FieldKind::Date),
        ..Chart::default()
    };
    let control = Control { kind: ControlKind::Chart(drawn), ..Control::default() }
        .at(0.0, top, width, height)
        .style(Style::new().font_size(9.0).color(&WizardOptions::default().ink));
    Ok(report.report_header(header.control(control)))
}

/// A file name made of the title's letters and digits.
fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "report".into() } else { out }
}
