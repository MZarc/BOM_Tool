//! Spreadsheet reading via calamine — replaces the SheetJS `xlsx` dependency
//! entirely (.xlsx/.xlsm/.xlsb/.ods/.xls and .csv).
//!
//! Value semantics mirror what `XLSX.read(..., {type:'array'})` +
//! `sheet_to_json({header:1, defval:''})` produced in the Electron app:
//!  - empty cells → ""
//!  - integral floats → integers (JSON `5`, not `5.0`)
//!  - date cells → raw Excel serial numbers (SheetJS without `cellDates`)
//!
//! Merged-cell info is not exposed through calamine's public API and is inert
//! in the app (no logic reads it), so it travels as an empty list.

use crate::engine::MergeRange;
use calamine::{Data, DataType, Reader, Sheets};
use serde_json::Value;
use std::io::Cursor;

pub fn is_csv(filename: &str) -> bool {
    filename.to_ascii_lowercase().ends_with(".csv")
}

pub enum Book {
    /// Any calamine-supported workbook (auto-detected: xls/xlsx/xlsb/ods)
    Workbook(Sheets<Cursor<Vec<u8>>>),
    /// Parsed CSV (calamine 0.40 dropped CSV support)
    Csv(Vec<Vec<Value>>),
}

impl Book {
    pub fn open(bytes: &[u8], filename: &str) -> Result<Self, String> {
        if is_csv(filename) {
            Ok(Book::Csv(parse_csv(bytes)))
        } else {
            let sheets = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec()))
                .map_err(|e| format!("Not a valid spreadsheet file: {e}"))?;
            Ok(Book::Workbook(sheets))
        }
    }

    pub fn sheet_names(&mut self) -> Vec<String> {
        match self {
            Book::Workbook(s) => s.sheet_names(),
            Book::Csv(_) => vec!["Sheet1".to_string()],
        }
    }

    pub fn sheet_aoa(&mut self, name: &str) -> Result<Vec<Vec<Value>>, String> {
        match self {
            Book::Workbook(s) => {
                let range = s
                    .worksheet_range(name)
                    .map_err(|e| format!("Failed to read sheet \"{name}\": {e}"))?;
                Ok(range_to_aoa(&range))
            }
            Book::Csv(aoa) => Ok(aoa.clone()),
        }
    }
}

fn range_to_aoa(range: &calamine::Range<Data>) -> Vec<Vec<Value>> {
    let (rows, cols) = range.get_size();
    (0..rows)
        .map(|r| {
            (0..cols)
                .map(|c| data_to_json(range.get_value((r as u32, c as u32)).unwrap_or(&Data::Empty)))
                .collect()
        })
        .collect()
}

/// Excel serial epoch: 1899-12-30T00:00:00 (the 1904-system-off serial base).
fn serial_epoch() -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(1899, 12, 30)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .unwrap()
}

fn number_or_string(f: f64) -> Value {
    // JS renders integral floats without a decimal part
    if f.fract() == 0.0 && f.abs() < 9.2e18 {
        Value::from(f as i64)
    } else if let Some(n) = serde_json::Number::from_f64(f) {
        Value::Number(n)
    } else {
        Value::String(f.to_string())
    }
}

fn data_to_json(cell: &Data) -> Value {
    match cell {
        Data::Empty => Value::String(String::new()),
        Data::Bool(b) => Value::Bool(*b),
        Data::Int(i) => Value::from(*i),
        Data::Float(f) => number_or_string(*f),
        Data::String(s) => Value::String(s.clone()),
        Data::DateTime(_) => {
            // SheetJS (no cellDates) returns the raw serial number for dates
            match DataType::as_datetime(cell) {
                Some(naive) => {
                    let delta = naive.signed_duration_since(serial_epoch());
                    number_or_string(delta.num_milliseconds() as f64 / 86_400_000.0)
                }
                None => Value::String(String::new()),
            }
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => Value::String(s.clone()),
        Data::Error(e) => Value::String(e.to_string()),
    }
}

// ─── CSV (minimal RFC 4180, mirrors SheetJS numeric coercion) ────────────────

fn looks_numeric(s: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$").unwrap()
    });
    re.is_match(s)
}

fn csv_field_to_value(s: &str) -> Value {
    if !s.is_empty() && looks_numeric(s) {
        if let Ok(f) = s.parse::<f64>() {
            if f.is_finite() {
                return number_or_string(f);
            }
        }
    }
    Value::String(s.to_string())
}

fn parse_csv(bytes: &[u8]) -> Vec<Vec<Value>> {
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    // SheetJS strips a leading UTF-8 BOM from CSV; do the same so the first
    // header cell doesn't become "\u{FEFF}MPN"
    if text.starts_with('\u{FEFF}') {
        text.remove(0);
    }
    let mut rows: Vec<Vec<Value>> = vec![];
    let mut row: Vec<Value> = vec![];
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            row.push(csv_field_to_value(&field));
            field.clear();
        } else if c == '\n' {
            row.push(csv_field_to_value(&field));
            field.clear();
            rows.push(std::mem::take(&mut row));
        } else if c != '\r' {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(csv_field_to_value(&field));
        rows.push(row);
    }
    rows
}

// ─── High-level entry points ─────────────────────────────────────────────────

/// Parse a workbook sheet end-to-end (read → AOA → engine).
pub fn parse_workbook_sheet(
    bytes: &[u8],
    filename: &str,
    sheet_name: &str,
) -> Result<crate::engine::ParseResult, String> {
    let mut book = Book::open(bytes, filename)?;
    let aoa = book.sheet_aoa(sheet_name)?;
    let merges: Vec<MergeRange> = vec![]; // not exposed by calamine; inert in app logic
    Ok(crate::engine::parse_sheet(&aoa, merges, filename, Some(sheet_name.to_string())))
}

pub fn list_sheets(bytes: &[u8], filename: &str) -> Result<Vec<String>, String> {
    let mut book = Book::open(bytes, filename)?;
    Ok(book.sheet_names())
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn csv_parses_quoted_fields_and_numbers() {
        let csv = "MPN,Qty,Designator\n\"RES, 10K\",10,\"R1, R2\"\nCAP-1,3.5,C3\n";
        let rows = parse_csv(csv.as_bytes());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][0], json!("MPN"));
        assert_eq!(rows[1][0], json!("RES, 10K"));
        assert_eq!(rows[1][1], json!(10));
        assert_eq!(rows[1][2], json!("R1, R2"));
        assert_eq!(rows[2][1], json!(3.5));
    }

    #[test]
    fn csv_handles_escaped_quotes_and_crlf() {
        let csv = "A,B\r\n\"say \"\"hi\"\"\",2\r\n";
        let rows = parse_csv(csv.as_bytes());
        assert_eq!(rows[1][0], json!("say \"hi\""));
        assert_eq!(rows[1][1], json!(2));
    }

    #[test]
    fn csv_strips_leading_bom() {
        let bytes = "\u{FEFF}MPN,Qty\nA,1".as_bytes().to_vec();
        let rows = parse_csv(&bytes);
        assert_eq!(rows[0][0], json!("MPN"));
    }

    #[test]
    fn csv_feeds_the_parser_engine() {
        let csv = "MPN,Qty,Designator\nRES-001,10,R1, R2\n";
        // note: unquoted comma inside designator splits into two cells — same
        // as SheetJS; quoted fields are the correct way (see test above)
        let rows = parse_csv(csv.as_bytes());
        let res = crate::engine::parse_sheet(&rows, vec![], "t.csv", Some("Sheet1".into()));
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.rows[0].mpn, "RES-001");
        assert_eq!(res.rows[0].qty, 10);
    }

    #[test]
    fn integral_floats_serialize_as_integers() {
        assert_eq!(data_to_json(&Data::Float(5.0)), json!(5));
        assert_eq!(data_to_json(&Data::Float(2.5)), json!(2.5));
        assert_eq!(data_to_json(&Data::Empty), json!(""));
    }

    /// End-to-end against the repo's real sample workbook (calamine I/O,
    /// header detection, mapping and row building on actual xlsx bytes).
    #[test]
    fn parses_real_sample_workbook() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../samples/pnp.xlsx");
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("samples/pnp.xlsx not found — skipping");
            return;
        };
        let names = list_sheets(&bytes, "pnp.xlsx").expect("sheet list");
        assert!(!names.is_empty(), "sample workbook has no sheets");
        let res = parse_workbook_sheet(&bytes, "pnp.xlsx", &names[0]).expect("parse");
        eprintln!(
            "sheet={} header_row={} mapping={:?} rows={} available={:?}",
            names[0], res.header_row_idx, res.column_mapping, res.rows.len(), res.available_columns
        );
        assert!(!res.rows.is_empty(), "sample workbook parsed to zero rows");
        assert!(res.rows.iter().all(|r| r.original_row_idx > 0));
    }
}
