//! BOM parsing engine — 1:1 port of `src/lib/bom/bom-processor.ts` (parse side).
//!
//! Header detection, column auto-mapping and row construction mirror the
//! TypeScript implementation exactly so parsed output is byte-identical.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::OnceLock;

// ─── Shared row types ─────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ColumnMapping {
    pub mpn: Option<String>,
    pub qty: Option<String>,
    pub designators: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OriginalData {
    pub mpn: String,
    pub qty: i64,
    pub designators: Vec<String>,
    pub description: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QtyInfo {
    pub expected: i64,
    pub actual: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MpnInfo {
    pub expected: String,
    pub actual: String,
}

/// Mirrors the TS `BOMRow` interface. Sets (duplicateDesignators,
/// swappedDesignators, modifiedFields) travel as arrays; the frontend
/// re-hydrates them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BomRow {
    pub mpn: String,
    pub qty: i64,
    pub designators: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub duplicate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate_designators: Option<Vec<String>>,
    #[serde(default)]
    pub qty_mismatch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qty_mismatch_result: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swapped_result: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swapped_designators: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_qty_info: Option<QtyInfo>,
    // serde's camelCase would yield "comparisonMpnInfo" — the UI reads "comparisonMPNInfo"
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "comparisonMPNInfo")]
    pub comparison_mpn_info: Option<MpnInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_designators: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_fields: Option<Vec<String>>,
    pub original_row_idx: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_data: Option<OriginalData>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CellIdx {
    pub r: i64,
    pub c: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MergeRange {
    pub s: CellIdx,
    pub e: CellIdx,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ParseResult {
    pub rows: Vec<BomRow>,
    pub raw_data: Vec<Value>,
    #[serde(rename = "rawAOA")]
    pub raw_aoa: Vec<Vec<Value>>,
    pub header_row_idx: i64,
    pub column_mapping: ColumnMapping,
    pub needs_manual_mapping: bool,
    pub available_columns: Vec<String>,
    pub filename: String,
    pub merges: Vec<MergeRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet_name: Option<String>,
}

// ─── Header aliases (verbatim from bom-processor.ts) ─────────────────────────

const MPN_ALIASES: &[&str] = &[
    "manufacturer part number", "manufacturerpartnumber", "manufacturer_part_number",
    "part number", "partnumber", "part_number", "part name", "partname",
    "part number0", "part number1", "partnumber0", "partnumber1",
    "mpn", "mfr pn", "mfr_pn", "manufacturer pn", "mfr part no",
    "item_number", "part_order_code", "order_code", "component_pn",
    "part_num", "part_no", "mfr_part_num",
];
const QTY_ALIASES: &[&str] = &[
    "qty", "quantity", "count", "amount", "total", "total qty", "total quantity",
    "qnty", "q", "qty/board", "qty/ board", "qty per board", "required qty",
];
const REF_ALIASES: &[&str] = &[
    "ref", "reference", "designator", "designators", "refdes", "ref des", "ref designator",
    "position", "position no", "position no.", "components", "references",
    "ref no", "reference designator", "reference designators", "location", "placement",
    "ref_des", "ref_designator", "position_no",
];
const DESC_ALIASES: &[&str] = &[
    "description", "desc", "component description", "part description", "remarks", "comment", "product description",
];

fn all_bom_keywords() -> &'static Vec<&'static str> {
    static KW: OnceLock<Vec<&'static str>> = OnceLock::new();
    KW.get_or_init(|| {
        MPN_ALIASES.iter().chain(QTY_ALIASES.iter()).chain(REF_ALIASES.iter()).chain(DESC_ALIASES.iter())
            .copied().collect()
    })
}

// ─── JS value helpers (String() / parseFloat() parity) ───────────────────────

/// `String(value ?? '')` for JSON values arriving from the frontend or calamine.
pub fn js_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 && f.abs() < 9.2e18 {
                    (f as i64).to_string()
                } else {
                    format!("{f}")
                }
            } else {
                String::new()
            }
        }
        Value::Bool(b) => b.to_string(),
        _ => String::new(), // null / undefined → ''
    }
}

/// `Math.floor(parseFloat(s)) || 0`, tolerating "1,000" / "1,000.5" grouping.
fn qty_from_str(s: &str) -> i64 {
    let trimmed = s.trim();
    let ungrouped;
    let s = if looks_grouped_number(trimmed) {
        ungrouped = trimmed.replace(',', "");
        ungrouped.as_str()
    } else {
        trimmed
    };
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"^\s*[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?").unwrap()
    });
    let Some(m) = re.find(s) else { return 0 };
    let parsed: f64 = match m.as_str().trim().parse() {
        Ok(v) => v,
        Err(_) => return 0,
    };
    if !parsed.is_finite() {
        return 0;
    }
    let floored = parsed.floor();
    if floored == 0.0 {
        return 0;
    }
    if floored >= 9.2e18 {
        return i64::MAX;
    }
    if floored <= -9.2e18 {
        return i64::MIN;
    }
    floored as i64
}

/// `^\d{1,3}(,\d{3})+(\.\d+)?$` — thousands separators only.
fn looks_grouped_number(s: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^\d{1,3}(,\d{3})+(\.\d+)?$").unwrap());
    re.is_match(s)
}

/// `split(',').map(trim).filter(Boolean)`
fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

// ─── Header detection & mapping ──────────────────────────────────────────────

/// Headers that must never be treated as the quantity column (e.g. "Total Price").
fn qty_blocklisted(lower: &str) -> bool {
    ["price", "cost", "rate", "usd", "$"].iter().any(|w| lower.contains(w))
}

/// Auto-detect column mapping from Excel headers (3-phase: exact → prefix → contains).
/// Tracks consumed columns so one header can never fill two roles.
pub fn auto_map_headers(headers: &[String]) -> ColumnMapping {
    let lower: Vec<(String, String, usize)> = headers
        .iter()
        .enumerate()
        .map(|(index, h)| (h.clone(), h.to_lowercase().trim().to_string(), index))
        .collect();
    let mut used: Vec<bool> = vec![false; headers.len()];

    let mut find_best = |aliases: &[&str], blocked: Option<fn(&str) -> bool>| -> Option<String> {
        let candidates: Vec<&(String, String, usize)> = lower
            .iter()
            .filter(|(_, l, i)| {
                !l.is_empty() && !used[*i] && !blocked.is_some_and(|b| b(l))
            })
            .collect();

        // Phase 1: Exact match
        for a in aliases {
            if let Some((orig, _, i)) = candidates.iter().find(|(_, l, _)| l == a) {
                used[*i] = true;
                return Some(orig.clone());
            }
        }
        // Phase 2: Starts with (single-character aliases are too greedy)
        for a in aliases {
            if a.chars().count() < 2 {
                continue;
            }
            if let Some((orig, _, i)) = candidates.iter().find(|(_, l, _)| l.starts_with(a)) {
                used[*i] = true;
                return Some(orig.clone());
            }
        }
        // Phase 3: Contains (only aliases ≥3 chars, avoids false positives)
        for a in aliases {
            if a.chars().count() < 3 {
                continue;
            }
            if let Some((orig, _, i)) = candidates.iter().find(|(_, l, _)| l.contains(a)) {
                used[*i] = true;
                return Some(orig.clone());
            }
        }
        None
    };

    ColumnMapping {
        mpn: find_best(MPN_ALIASES, None),
        qty: find_best(QTY_ALIASES, Some(qty_blocklisted)),
        designators: find_best(REF_ALIASES, None),
        description: find_best(DESC_ALIASES, None),
    }
}

/// Score a row by how many cells look like BOM column header keywords.
pub fn score_row_as_header(row: &[Value]) -> f64 {
    let keywords = all_bom_keywords();
    let mut score = 0.0f64;
    for cell in row {
        let Value::String(s) = cell else { continue }; // non-strings never score
        let lower = s.to_lowercase().trim().to_string();
        if lower.chars().count() < 2 {
            continue;
        }
        if keywords.iter().any(|k| *k == lower.as_str()) {
            score += 3.0; // exact match — very likely a header cell
        } else {
            let first_word = lower.split(' ').next().unwrap_or("");
            let partial = keywords.iter().any(|k| {
                lower.contains(k) || (first_word.chars().count() >= 3 && k.starts_with(first_word))
            });
            score += if partial { 1.0 } else { 0.1 };
        }
    }
    score
}

/// Find the best header row in a 2D array (scan first 25 rows).
pub fn find_header_row(raw: &[Vec<Value>]) -> usize {
    let scan_depth = raw.len().min(25);
    let mut best_score = 0.0f64;
    let mut header_row_idx = -1i64;

    for i in 0..scan_depth {
        let score = score_row_as_header(&raw[i]);
        if score > best_score {
            best_score = score;
            header_row_idx = i as i64;
        }
    }

    // Only trust a row that actually matched BOM keywords. Weak noise scores
    // must not beat the positional fallback.
    if best_score >= 1.0 && header_row_idx != -1 {
        return header_row_idx as usize;
    }

    for i in 0..scan_depth {
        let non_empty = raw[i]
            .iter()
            .filter(|c| matches!(c, Value::String(s) if s.trim().chars().count() > 1))
            .count();
        if non_empty >= 3 {
            return i;
        }
    }
    0
}

/// Build a stable, duplicate-safe header list (matches XLSX's `_1` suffix convention).
pub fn build_headers(header_row: &[Value]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    header_row
        .iter()
        .enumerate()
        .map(|(idx, h)| {
            // String(h ?? '').replace(/\r?\n/g, ' ').trim()
            let trimmed = js_str(h)
                .replace("\r\n", " ")
                .replace('\n', " ")
                .trim()
                .to_string();
            let name = if trimmed.is_empty() {
                format!("_COL_{idx}")
            } else {
                trimmed
            };
            let count = seen.entry(name.clone()).or_insert(0);
            let result = if *count == 0 {
                name
            } else {
                format!("{name}_{count}")
            };
            *count += 1;
            result
        })
        .collect()
}

// ─── Sheet parsing ───────────────────────────────────────────────────────────

fn empty_result() -> ParseResult {
    ParseResult {
        rows: vec![],
        raw_data: vec![],
        raw_aoa: vec![],
        header_row_idx: 0,
        column_mapping: ColumnMapping::default(),
        needs_manual_mapping: false,
        available_columns: vec![],
        filename: String::new(),
        merges: vec![],
        sheet_name: None,
    }
}

/// Full pipeline: raw 2D array → header row detection → data rows → mapping → BOM rows.
pub fn parse_sheet(
    aoa: &[Vec<Value>],
    merges: Vec<MergeRange>,
    filename: &str,
    sheet_name: Option<String>,
) -> ParseResult {
    if aoa.is_empty() {
        return empty_result();
    }

    // Step 1: find header row by scoring
    let header_row_idx = find_header_row(aoa);

    // Step 2: build duplicate-safe header array with positional placeholders
    let headers = build_headers(&aoa[header_row_idx]);

    // Step 3: build data rows
    // Only fully empty rows are skipped. Sparse data rows (e.g. a text qty and
    // no description) are still valid BOM rows and must not be dropped.
    let mut raw_data: Vec<Value> = vec![];
    for i in (header_row_idx + 1)..aoa.len() {
        let row = &aoa[i];
        let has_data = row
            .iter()
            .any(|c| !matches!(c, Value::String(s) if s.is_empty()) && !c.is_null());
        if !has_data {
            continue;
        }
        let mut obj = Map::new();
        obj.insert("__rowIdx".to_string(), Value::from(i as i64));
        for (idx, h) in headers.iter().enumerate() {
            let v = row.get(idx).cloned().unwrap_or(Value::String(String::new()));
            let v = if v.is_null() { Value::String(String::new()) } else { v };
            obj.insert(h.clone(), v);
        }
        raw_data.push(Value::Object(obj));
    }

    let mapping = auto_map_headers(&headers);
    let rows = parse_bom_with_mapping(&raw_data, &mapping, header_row_idx as i64);
    let needs_manual_mapping =
        !(mapping.mpn.is_some() && mapping.qty.is_some() && mapping.designators.is_some());
    let available_columns: Vec<String> = headers
        .iter()
        .filter(|h| !h.starts_with("_COL_"))
        .cloned()
        .collect();

    ParseResult {
        rows,
        raw_data,
        raw_aoa: aoa.to_vec(),
        header_row_idx: header_row_idx as i64,
        column_mapping: mapping,
        needs_manual_mapping,
        available_columns,
        filename: filename.to_string(),
        merges,
        sheet_name,
    }
}

/// Parse raw data rows using a given column mapping (port of parseBOMWithMapping).
pub fn parse_bom_with_mapping(
    raw_data: &[Value],
    mapping: &ColumnMapping,
    header_row_idx: i64,
) -> Vec<BomRow> {
    // Pass 1: count designator occurrences globally (comma-split only, no expansion)
    let mut global_counts: HashMap<String, i64> = HashMap::new();
    for row in raw_data {
        let raw_des_str = mapping
            .designators
            .as_ref()
            .map(|col| js_str(row.get(col).unwrap_or(&Value::Null)))
            .unwrap_or_default();
        for d in split_csv(&raw_des_str) {
            *global_counts.entry(d.to_uppercase()).or_insert(0) += 1;
        }
    }

    raw_data
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let get = |col: &Option<String>| -> &Value {
                row.get(col.as_deref().unwrap_or("")).unwrap_or(&Value::Null)
            };
            let mpn = js_str(get(&mapping.mpn)).trim().to_string();
            let qty = if mapping.qty.is_some() {
                qty_from_str(&js_str(get(&mapping.qty)))
            } else {
                0
            };
            let description = js_str(get(&mapping.description)).trim().to_string();
            let raw_des_str = js_str(get(&mapping.designators));

            // Strictly comma-based designator list (no automatic formatting)
            let designators = split_csv(&raw_des_str);

            let mut row_dups: Vec<String> = vec![];
            for d in &designators {
                let k = d.to_uppercase();
                if global_counts.get(&k).copied().unwrap_or(0) > 1 && !row_dups.contains(&k) {
                    row_dups.push(k);
                }
            }

            let final_qty = if qty > 0 { qty } else { designators.len() as i64 };

            BomRow {
                mpn,
                qty: final_qty,
                designators: designators.clone(),
                description,
                duplicate: !row_dups.is_empty(),
                duplicate_designators: Some(row_dups),
                qty_mismatch: designators.len() as i64 != final_qty,
                raw_designators: Some(raw_des_str),
                modified_fields: Some(vec![]),
                original_row_idx: row
                    .get("__rowIdx")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(idx as i64 + header_row_idx + 1)
                    + 1,
                original_data: Some(OriginalData {
                    mpn: js_str(get(&mapping.mpn)).trim().to_string(),
                    qty: final_qty,
                    designators,
                    description: {
                        let d = js_str(get(&mapping.description)).trim().to_string();
                        if d.is_empty() { String::new() } else { d }
                    },
                }),
                ..Default::default()
            }
        })
        .collect()
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hdr(mpn: &str, qty: &str, des: &str) -> Vec<String> {
        vec![mpn.to_string(), qty.to_string(), des.to_string()]
    }

    #[test]
    fn maps_standard_headers() {
        let m = auto_map_headers(&hdr("MPN", "Qty", "Designators"));
        assert_eq!(m.mpn.as_deref(), Some("MPN"));
        assert_eq!(m.qty.as_deref(), Some("Qty"));
        assert_eq!(m.designators.as_deref(), Some("Designators"));
    }

    #[test]
    fn maps_alias_headers_with_prefix_and_contains() {
        let m = auto_map_headers(&vec![
            "Manufacturer Part Number".to_string(),
            "Quantity/board".to_string(),
            "RefDes".to_string(),
        ]);
        assert_eq!(m.mpn.as_deref(), Some("Manufacturer Part Number"));
        assert_eq!(m.qty.as_deref(), Some("Quantity/board"));
        assert_eq!(m.designators.as_deref(), Some("RefDes"));
        assert!(m.description.is_none());
    }

    #[test]
    fn short_alias_does_not_false_positive_on_contains() {
        // 'q' is a qty alias but <3 chars → phase 3 must skip it
        let m = auto_map_headers(&hdr("Part Number", "Amount per board", "Reference"));
        assert_eq!(m.qty.as_deref(), Some("Amount per board")); // 'amount' matched (≥3)
    }

    #[test]
    fn header_row_skips_title_block() {
        let aoa = vec![
            vec![json!("Acme Corp BOM")],
            vec![json!("")],
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("RES-001"), json!(10), json!("R1, R2")],
        ];
        assert_eq!(find_header_row(&aoa), 2);
    }

    #[test]
    fn parses_rows_with_rowidx_qty_and_dups() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("RES-001"), json!(10), json!("R1, R2")],
            vec![json!("CAP-002"), json!("3.7"), json!("C1; C2; C3")],
            vec![json!(""), json!(0), json!("")], // skipped: no data... (qty 0 counts as data!)
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", Some("Sheet1".into()));
        assert_eq!(res.header_row_idx, 0);
        assert!(!res.needs_manual_mapping);
        assert_eq!(res.rows.len(), 3); // row with qty 0 still has data
        let r0 = &res.rows[0];
        assert_eq!(r0.mpn, "RES-001");
        assert_eq!(r0.qty, 10);
        assert_eq!(r0.designators, vec!["R1", "R2"]);
        assert_eq!(r0.original_row_idx, 2); // __rowIdx 1 + 1
        assert!(!r0.duplicate);
        // "3.7" → floor 3
        assert_eq!(res.rows[1].qty, 3);
        // semicolons are NOT split at parse time (comma-only) → one designator
        assert_eq!(res.rows[1].designators, vec!["C1; C2; C3"]);
    }

    #[test]
    fn qty_autofills_from_designator_count() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("RES-001"), json!(0), json!("R1, R2, R3")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.rows[0].qty, 3);
        assert!(!res.rows[0].qty_mismatch);
    }

    #[test]
    fn duplicate_designators_flagged() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("A"), json!(1), json!("R1")],
            vec![json!("B"), json!(1), json!("R1")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert!(res.rows[0].duplicate);
        assert_eq!(res.rows[0].duplicate_designators, Some(vec!["R1".to_string()]));
        assert!(res.rows[1].duplicate);
    }

    #[test]
    fn footer_rows_skipped() {
        // Sparse footer-like rows are no longer dropped — only fully empty rows are.
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("RES-001"), json!(10), json!("R1")],
            vec![json!("Note:"), json!(""), json!("signed by X")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.rows.len(), 2);
        assert_eq!(res.rows[1].mpn, "Note:");
    }

    #[test]
    fn qty_positive_with_zero_designators_is_mismatch() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("A"), json!(2), json!("")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.rows[0].qty, 2);
        assert!(res.rows[0].qty_mismatch);
    }

    #[test]
    fn grouped_thousands_qty_parses() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            vec![json!("A"), json!("1,000"), json!("R1")],
            vec![json!("B"), json!("1,234.9"), json!("R2")],
            vec![json!("C"), json!("1,5"), json!("R3")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.rows[0].qty, 1000);
        assert_eq!(res.rows[1].qty, 1234);
        assert_eq!(res.rows[2].qty, 1); // not grouped → parseFloat prefix
    }

    #[test]
    fn duplicate_headers_get_suffix_and_blank_headers_placeholder() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Qty"), json!(""), json!("Designator")],
            vec![json!("A"), json!(1), json!(2), json!("x"), json!("R1")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.raw_data[0]["Qty"], json!(1));
        assert_eq!(res.raw_data[0]["Qty_1"], json!(2));
        assert_eq!(res.raw_data[0]["_COL_3"], json!("x"));
    }

    #[test]
    fn columns_are_not_reused_and_price_is_not_qty() {
        let m = auto_map_headers(&[
            "Part Number".to_string(),
            "Total Price".to_string(),
            "Description".to_string(),
        ]);
        assert_eq!(m.mpn.as_deref(), Some("Part Number"));
        assert_eq!(m.qty, None);

        let m2 = auto_map_headers(&hdr("Qty", "Quantity", "Designator"));
        assert_eq!(m2.qty.as_deref(), Some("Qty"));

        // "Part Number" matched as MPN must not also match description via contains.
        let m3 = auto_map_headers(&hdr("Part Number", "Qty", "Designator"));
        assert!(m3.description.is_none());
    }

    #[test]
    fn weak_header_noise_falls_back_to_position() {
        let aoa = vec![
            vec![json!("a"), json!("b"), json!("c")],
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
        ];
        // row 1 scores 9 (3 exact keywords); row 0 would score only 0.3
        assert_eq!(find_header_row(&aoa), 1);
    }

    #[test]
    fn blank_headers_get_col_placeholder() {
        let aoa = vec![
            vec![json!("MPN"), json!(""), json!("Designator")],
            vec![json!("A"), json!(5), json!("R1")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.available_columns, vec!["MPN", "Designator"]);
        // _COL_1 not offered for mapping, but data preserved in rawData
        assert_eq!(res.raw_data[0]["_COL_1"], json!(5));
    }

    #[test]
    fn qty_parsing_matches_js_parsefloat_floor() {
        assert_eq!(qty_from_str("1e3"), 1000);
        assert_eq!(qty_from_str("12pcs"), 12);
        assert_eq!(qty_from_str("3.7"), 3);
        assert_eq!(qty_from_str("  42  "), 42);
        assert_eq!(qty_from_str("-5"), -5);
        assert_eq!(qty_from_str(""), 0);
        assert_eq!(qty_from_str("abc"), 0);
    }

    #[test]
    fn scientific_and_text_qty_parse() {
        let aoa = vec![
            vec![json!("MPN"), json!("Qty"), json!("Designator")],
            // numeric qty cells (what calamine/SheetJS produce for numbers)
            vec![json!("A"), json!(1000), json!("R1")],
            // string qty cells survive the footer heuristic via a 3rd string
            // column, then parseFloat-prefix applies ("1e3" → 1000)
            vec![json!("B"), json!("1e3"), json!("R2"), json!("desc here")],
            vec![json!("C"), json!("12pcs"), json!("R3"), json!("more text")],
        ];
        let res = parse_sheet(&aoa, vec![], "t.xlsx", None);
        assert_eq!(res.rows.len(), 3);
        assert_eq!(res.rows[0].qty, 1000);
        assert_eq!(res.rows[1].qty, 1000);
        assert_eq!(res.rows[2].qty, 12);
    }
}
