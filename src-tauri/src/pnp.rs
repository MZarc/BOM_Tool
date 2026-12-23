//! PnP (Pick & Place) module — 1:1 port of `src/lib/bom/pnp-parser.ts`
//! (Altium text parsing) plus the PnP-vs-BOM audit that lives in
//! `pnp-validator.tsx`.

use crate::engine::BomRow;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PnpRow {
    pub designator: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ValidationResult {
    pub designator: String,
    pub pnp_desc: String,
    pub bom_desc: String,
    /// "match" | "mismatch" | "not_in_bom" | "not_in_pnp"
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_idx: Option<i64>,
}

/// Split text into lines the way JS `split(/\r?\n/)` does.
fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// Split one delimited line, honoring double-quoted fields.
fn split_delimited(line: &str, delimiter: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == delimiter {
            out.push(field.trim().to_string());
            field.clear();
        } else {
            field.push(ch);
        }
    }
    out.push(field.trim().to_string());
    out
}

/// Pick the delimiter that splits the header into the most fields.
fn detect_delimiter(header: &str) -> Option<char> {
    let mut best = None;
    let mut best_count = 1usize;
    for d in ['\t', ',', ';', '|'] {
        let count = split_delimited(header, d).len();
        if count > best_count {
            best = Some(d);
            best_count = count;
        }
    }
    best
}

fn set_pnp_field(row: &mut PnpRow, name: &str, val: String) {
    match name {
        "designator" => row.designator = val,
        "description" => row.description = val,
        "comment" => row.comment = Some(val),
        "layer" => row.layer = Some(val),
        "footprint" => row.footprint = Some(val),
        "x" => row.x = Some(val),
        "y" => row.y = Some(val),
        "rotation" => row.rotation = Some(val),
        _ => {}
    }
}

/// Parse Altium Pick and Place text exports: tab/comma/semicolon/pipe-delimited
/// files (quoted fields included) and the legacy fixed-width .txt layout.
pub fn parse_altium(text: &str) -> Vec<PnpRow> {
    let lines = split_lines(text);

    // 1. Find the header line (starts with Designator, contains Description)
    let Some(header_idx) = lines
        .iter()
        .position(|l| l.trim().starts_with("Designator") && l.contains("Description"))
    else {
        return vec![];
    };
    let header = lines[header_idx];

    let cols: [(&str, &str); 8] = [
        ("designator", "Designator"),
        ("comment", "Comment"),
        ("layer", "Layer"),
        ("footprint", "Footprint"),
        ("x", "Center-X"),
        ("y", "Center-Y"),
        ("rotation", "Rotation"),
        ("description", "Description"),
    ];

    let mut results: Vec<PnpRow> = vec![];

    if let Some(delimiter) = detect_delimiter(header) {
        // 2a. Delimited layout — map header labels to field indexes
        let header_fields = split_delimited(header, delimiter);
        let field_for = |label: &str| -> Option<usize> {
            let lower_label = label.to_lowercase();
            header_fields
                .iter()
                .position(|f| f.trim().to_lowercase().starts_with(&lower_label))
        };
        let indexes: Vec<(&str, Option<usize>)> =
            cols.iter().map(|(name, label)| (*name, field_for(label))).collect();
        let designator_idx = indexes
            .iter()
            .find(|(name, _)| *name == "designator")
            .and_then(|(_, idx)| *idx);

        for line in &lines[header_idx + 1..] {
            if line.trim().is_empty() || line.starts_with('=') {
                continue;
            }
            let fields = split_delimited(line, delimiter);
            let mut row = PnpRow::default();
            for (name, index) in &indexes {
                if let Some(i) = index {
                    set_pnp_field(&mut row, name, fields.get(*i).cloned().unwrap_or_default());
                }
            }
            let designator_present = designator_idx
                .and_then(|i| fields.get(i))
                .is_some_and(|d| !d.is_empty());
            if !row.designator.is_empty() || designator_present {
                results.push(row);
            }
        }
        return results;
    }

    // 2b. Fixed-width layout — column positions based on header labels
    // (char indices — safe for non-ASCII descriptions where byte/UTF-16
    // offsets would diverge)
    let header_chars: Vec<char> = header.chars().collect();
    let mut positions: Vec<(&str, usize)> = cols
        .iter()
        .filter_map(|(name, label)| {
            let lchars: Vec<char> = label.chars().collect();
            header_chars
                .windows(lchars.len())
                .position(|w| w == lchars.as_slice())
                .map(|p| (*name, p))
        })
        .collect();
    positions.sort_by_key(|(_, p)| *p); // stable, like Array.prototype.sort

    // 3. Parse data lines
    for line in &lines[header_idx + 1..] {
        if line.trim().is_empty() || line.starts_with('=') {
            continue;
        }
        let line_chars: Vec<char> = line.chars().collect();
        let mut row = PnpRow::default();

        for j in 0..positions.len() {
            let (name, start) = positions[j];
            let end = positions
                .get(j + 1)
                .map(|(_, p)| *p)
                .unwrap_or(line_chars.len());
            let mut val: String = line_chars[start..end.min(line_chars.len()).max(start)]
                .iter()
                .collect();
            val = val.trim().to_string();
            // strip one leading and one trailing quote (JS: replace(/^"|"$/g, ''))
            if val.starts_with('"') {
                val = val[1..].to_string();
            }
            if val.ends_with('"') && !val.is_empty() {
                val = val[..val.len() - 1].to_string();
            }
            set_pnp_field(&mut row, name, val);
        }

        if !row.designator.is_empty() {
            results.push(row);
        }
    }

    results
}

/// Natural (numeric-aware) string comparison approximating
/// `localeCompare(b, undefined, { numeric: true })`.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);

    while i < ac.len() && j < bc.len() {
        if ac[i].is_ascii_digit() && bc[j].is_ascii_digit() {
            let sa = i;
            while i < ac.len() && ac[i].is_ascii_digit() {
                i += 1;
            }
            let sb = j;
            while j < bc.len() && bc[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = ac[sa..i].iter().collect();
            let nb: String = bc[sb..j].iter().collect();
            let ta = na.trim_start_matches('0');
            let tb = nb.trim_start_matches('0');
            match ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)) {
                Ordering::Equal => {}
                other => return other,
            }
        } else {
            let ca = ac[i].to_ascii_lowercase();
            let cb = bc[j].to_ascii_lowercase();
            if ca != cb {
                return ca.cmp(&cb);
            }
            i += 1;
            j += 1;
        }
    }

    (ac.len() - i).cmp(&(bc.len() - j))
}

/// Audit PnP placements against a master BOM (port of the results useMemo in
/// pnp-validator.tsx).
pub fn audit(pnp_rows: &[PnpRow], bom_rows: &[BomRow]) -> Vec<ValidationResult> {
    // 1. Index BOM by designator (last write wins, insertion order kept)
    let mut bom_map: IndexMap<String, (String, i64)> = IndexMap::new();
    for r in bom_rows {
        for d in &r.designators {
            bom_map.insert(
                d.trim().to_uppercase(),
                (r.description.clone(), r.original_row_idx),
            );
        }
    }

    // If PnP has no descriptions at all, only existence matters
    let pnp_has_any_desc = pnp_rows.iter().any(|r| !r.description.trim().is_empty());
    let skip_desc_check = !pnp_has_any_desc;

    // 2. Scan PnP and compare to BOM
    let mut stats: IndexMap<String, ValidationResult> = IndexMap::new();
    let mut processed_designators: HashSet<String> = HashSet::new();
    for p in pnp_rows {
        let d = p.designator.trim().to_uppercase();
        if d.is_empty() {
            continue;
        }
        processed_designators.insert(d.clone());

        let bom_data = bom_map.get(&d);
        let pnp_desc = p.description.clone();
        let bom_desc = bom_data.map(|(desc, _)| desc.clone()).unwrap_or_default();

        let status = if bom_data.is_some() {
            if skip_desc_check {
                "match"
            } else if pnp_desc.trim().to_lowercase() == bom_desc.trim().to_lowercase() {
                "match"
            } else {
                "mismatch"
            }
        } else {
            "not_in_bom"
        };

        stats.insert(
            d,
            ValidationResult {
                designator: p.designator.clone(),
                pnp_desc,
                bom_desc,
                status: status.to_string(),
                row_idx: bom_data.map(|(_, row)| *row),
            },
        );
    }

    // 3. Scan BOM for things missing in PnP
    for (d, (desc, row)) in &bom_map {
        if !processed_designators.contains(d) {
            stats.insert(
                d.clone(),
                ValidationResult {
                    designator: d.clone(),
                    pnp_desc: String::new(),
                    bom_desc: desc.clone(),
                    status: "not_in_pnp".to_string(),
                    row_idx: Some(*row),
                },
            );
        }
    }

    let mut out: Vec<ValidationResult> = stats.into_values().collect();
    out.sort_by(|a, b| natural_cmp(&a.designator, &b.designator));
    out
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const ALTUMIUM_TXT: &str = "\
Designator    Comment         Layer    Footprint     Center-X    Center-Y    Rotation    Description
R1            10k             Top      R0402         100.0       200.0       0           RES 10K 1%
C1            100n            Top      C0402         150.0       200.0       90          \"CAP 100N 5%\"
U1            IC              Top      QFN-32        300.0       400.0       0           \"MCU CORTEX\"

== Notes ==
";

    #[test]
    fn parses_altium_placement_file() {
        let rows = parse_altium(ALTUMIUM_TXT);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].designator, "R1");
        assert_eq!(rows[0].description, "RES 10K 1%");
        assert_eq!(rows[0].comment.as_deref(), Some("10k"));
        // quoted description loses exactly one layer of quotes
        assert_eq!(rows[1].description, "CAP 100N 5%");
        assert_eq!(rows[2].description, "MCU CORTEX");
        assert_eq!(rows[1].rotation.as_deref(), Some("90"));
    }

    #[test]
    fn no_header_returns_empty() {
        assert!(parse_altium("random text\nmore text").is_empty());
    }

    #[test]
    fn parses_tab_and_csv_delimited_exports() {
        let tsv = "Designator\tComment\tLayer\tFootprint\tCenter-X\tCenter-Y\tRotation\tDescription\nR1\t10k\tTop\tR0402\t10\t20\t0\t\"RES, 10K\"\n";
        let rows = parse_altium(tsv);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].designator, "R1");
        assert_eq!(rows[0].description, "RES, 10K");
        assert_eq!(rows[0].footprint.as_deref(), Some("R0402"));

        let csv = "Designator,Comment,Layer,Footprint,Center-X,Center-Y,Rotation,Description\nC1,100n,Top,C0402,1,2,90,\"CAP \"\"X\"\" 5%\"\n";
        let rows = parse_altium(csv);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].designator, "C1");
        assert_eq!(rows[0].description, "CAP \"X\" 5%");
        assert_eq!(rows[0].rotation.as_deref(), Some("90"));
    }

    fn bom_row(mpn: &str, des: &[&str], desc: &str, idx: i64) -> BomRow {
        BomRow {
            mpn: mpn.to_string(),
            qty: des.len() as i64,
            designators: des.iter().map(|d| d.to_string()).collect(),
            description: desc.to_string(),
            original_row_idx: idx,
            ..Default::default()
        }
    }

    #[test]
    fn audit_classifies_all_statuses() {
        let pnp = vec![
            PnpRow { designator: "R1".into(), description: "RES 10K 1%".into(), ..Default::default() },
            PnpRow { designator: "C1".into(), description: "WRONG DESC".into(), ..Default::default() },
            PnpRow { designator: "U9".into(), description: "GHOST".into(), ..Default::default() },
        ];
        let bom = vec![
            bom_row("A", &["R1"], "RES 10K 1%", 2),
            bom_row("B", &["C1"], "CAP 100N", 3),
            bom_row("C", &["U5"], "OTHER", 4),
        ];
        let res = audit(&pnp, &bom);
        let by_des: IndexMap<_, _> = res.iter().map(|r| (r.designator.clone(), r.clone())).collect();
        assert_eq!(by_des["R1"].status, "match");
        assert_eq!(by_des["R1"].row_idx, Some(2));
        assert_eq!(by_des["C1"].status, "mismatch");
        assert_eq!(by_des["U9"].status, "not_in_bom");
        assert_eq!(by_des["U5"].status, "not_in_pnp");
        assert_eq!(res.len(), 4);
    }

    #[test]
    fn audit_skips_desc_check_when_pnp_has_none() {
        let pnp = vec![PnpRow { designator: "R1".into(), description: String::new(), ..Default::default() }];
        let bom = vec![bom_row("A", &["R1"], "ANY DESCRIPTION", 2)];
        let res = audit(&pnp, &bom);
        assert_eq!(res[0].status, "match");
    }

    #[test]
    fn natural_sort_orders_numerically() {
        let mut v = vec!["R10", "R2", "R1", "C100", "C20"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["C20", "C100", "R1", "R2", "R10"]);
    }
}
