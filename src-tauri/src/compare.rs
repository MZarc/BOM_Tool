//! BOM comparison engine — 1:1 port of `src/lib/bom/bom-compare.ts`.
//! O(n) differential analysis keyed by MPN, with designator-first swap
//! detection. Insertion order is preserved (IndexMap) so result lists — and
//! therefore the UI panels and exported reports — match the TS output exactly.

use crate::engine::{BomRow, MpnInfo, QtyInfo};
use indexmap::IndexMap;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QtyMismatchEntry {
    pub mpn: String,
    pub expected_qty: i64,
    pub actual_qty: i64,
    pub expected_designators: Vec<String>,
    pub actual_designators: Vec<String>,
    pub source_row_indices: Vec<i64>,
    pub target_row_indices: Vec<i64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SwappedComponent {
    pub designator: String,
    // serde's camelCase would yield "sourceMpn"/"targetMpn" — the UI and the
    // Excel report read "sourceMPN"/"targetMPN"
    #[serde(rename = "sourceMPN")]
    pub source_mpn: String,
    #[serde(rename = "targetMPN")]
    pub target_mpn: String,
    pub source_row_idx: i64,
    pub target_row_idx: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SideRows {
    pub source: Vec<BomRow>,
    pub target: Vec<BomRow>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DesignatorOverlap {
    pub mpn: String,
    pub intersection: Vec<String>,
    pub missing_in_target: Vec<String>,
    pub extra_in_target: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BomDiff {
    pub missing: Vec<BomRow>,
    pub extra: Vec<BomRow>,
    pub qty_mismatch: Vec<QtyMismatchEntry>,
    pub designator_overlap: Vec<DesignatorOverlap>,
    pub swapped: Vec<SwappedComponent>,
    pub duplicates: SideRows,
    pub internal_qty_errors: SideRows,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonOutput {
    pub source: Vec<BomRow>,
    pub target: Vec<BomRow>,
    pub diff: BomDiff,
}

struct DesIndex {
    mpn: String,
    rows: Vec<usize>,
}

fn normalize(s: &str) -> String {
    s.trim().to_uppercase()
}

/// Full comparison of two BOMs using MPN as key.
pub fn compare(source_bom: &[BomRow], target_bom: &[BomRow]) -> ComparisonOutput {
    // Clone rows to avoid mutating the caller's state
    let mut source_copy: Vec<BomRow> = source_bom.to_vec();
    let mut target_copy: Vec<BomRow> = target_bom.to_vec();

    // Reset all comparison flags first (including any swappedDesignators
    // accumulated on the input rows by an earlier pass)
    for r in &mut source_copy {
        r.missing = Some(false);
        r.swapped_result = Some(false);
        r.qty_mismatch_result = Some(false);
        r.comparison_qty_info = None;
        r.comparison_mpn_info = None;
        r.swapped_designators = Some(vec![]);
    }
    for r in &mut target_copy {
        r.extra = Some(false);
        r.swapped_result = Some(false);
        r.qty_mismatch_result = Some(false);
        r.comparison_qty_info = None;
        r.comparison_mpn_info = None;
        r.swapped_designators = Some(vec![]);
    }

    let mut diff = BomDiff {
        missing: vec![],
        extra: vec![],
        qty_mismatch: vec![],
        designator_overlap: vec![],
        swapped: vec![],
        duplicates: SideRows {
            source: source_copy.iter().filter(|r| r.duplicate).cloned().collect(),
            target: target_copy.iter().filter(|r| r.duplicate).cloned().collect(),
        },
        internal_qty_errors: SideRows {
            source: source_copy.iter().filter(|r| r.qty_mismatch).cloned().collect(),
            target: target_copy.iter().filter(|r| r.qty_mismatch).cloned().collect(),
        },
    };

    // 1. Build lookup maps (indices keep borrowck happy; order = insertion order)
    let mut source_by_mpn: IndexMap<String, Vec<usize>> = IndexMap::new();
    for (i, r) in source_copy.iter().enumerate() {
        let k = normalize(&r.mpn);
        if k.is_empty() {
            continue; // blank cells are NOT the same part
        }
        source_by_mpn.entry(k).or_default().push(i);
    }

    let mut target_by_mpn: IndexMap<String, Vec<usize>> = IndexMap::new();
    for (i, r) in target_copy.iter().enumerate() {
        let k = normalize(&r.mpn);
        if k.is_empty() {
            continue;
        }
        target_by_mpn.entry(k).or_default().push(i);
    }

    let mut source_by_des: IndexMap<String, DesIndex> = IndexMap::new();
    for (i, r) in source_copy.iter().enumerate() {
        for d in &r.designators {
            let k = normalize(d);
            source_by_des
                .entry(k)
                .or_insert_with(|| DesIndex { mpn: r.mpn.clone(), rows: vec![] })
                .rows
                .push(i);
        }
    }

    let mut target_by_des: IndexMap<String, DesIndex> = IndexMap::new();
    for (i, r) in target_copy.iter().enumerate() {
        for d in &r.designators {
            let k = normalize(d);
            target_by_des
                .entry(k)
                .or_insert_with(|| DesIndex { mpn: r.mpn.clone(), rows: vec![] })
                .rows
                .push(i);
        }
    }

    // 2. Identify swaps (designator-first). Union order: source keys, then new target keys.
    let mut all_designators: Vec<&String> = source_by_des.keys().collect();
    for k in target_by_des.keys() {
        if !source_by_des.contains_key(k) {
            all_designators.push(k);
        }
    }
    for des in all_designators {
        let (Some(s), Some(t)) = (source_by_des.get(des), target_by_des.get(des)) else {
            continue;
        };
        let s_mpn = normalize(&s.mpn);
        let t_mpn = normalize(&t.mpn);
        if s_mpn.is_empty() || t_mpn.is_empty() || s_mpn == t_mpn {
            continue;
        }

        let source_row = s
            .rows
            .iter()
            .find(|&&ri| source_copy[ri].designators.iter().any(|d| normalize(d) == *des))
            .copied();
        let target_row = t
            .rows
            .iter()
            .find(|&&ri| target_copy[ri].designators.iter().any(|d| normalize(d) == *des))
            .copied();

        let (Some(si), Some(ti)) = (source_row, target_row) else {
            continue;
        };

        diff.swapped.push(SwappedComponent {
            designator: des.clone(),
            source_mpn: s.mpn.clone(),
            target_mpn: t.mpn.clone(),
            source_row_idx: source_copy[si].original_row_idx,
            target_row_idx: target_copy[ti].original_row_idx,
        });

        let upper = des.to_uppercase();
        for &ri in &s.rows {
            let r = &mut source_copy[ri];
            r.swapped_result = Some(true);
            r.comparison_mpn_info = Some(MpnInfo { expected: s.mpn.clone(), actual: t.mpn.clone() });
            let sd = r.swapped_designators.get_or_insert_with(Vec::new);
            if !sd.contains(&upper) {
                sd.push(upper.clone());
            }
        }
        for &ri in &t.rows {
            let r = &mut target_copy[ri];
            r.swapped_result = Some(true);
            r.comparison_mpn_info = Some(MpnInfo { expected: s.mpn.clone(), actual: t.mpn.clone() });
            let sd = r.swapped_designators.get_or_insert_with(Vec::new);
            if !sd.contains(&upper) {
                sd.push(upper.clone());
            }
        }
    }

    // 3. MPN-based comparison (iterate in insertion order for deterministic output)
    let source_mpn_keys: Vec<String> = source_by_mpn.keys().cloned().collect();
    for mpn in source_mpn_keys {
        let s_rows = &source_by_mpn[&mpn];
        match target_by_mpn.get(&mpn) {
            None => {
                for &ri in s_rows {
                    source_copy[ri].missing = Some(true);
                    diff.missing.push(source_copy[ri].clone());
                }
            }
            Some(t_rows) => {
                let s_total: i64 = s_rows.iter().map(|&ri| source_copy[ri].qty).sum();
                let t_total: i64 = t_rows.iter().map(|&ri| target_copy[ri].qty).sum();

                if s_total != t_total {
                    for &ri in s_rows {
                        source_copy[ri].qty_mismatch_result = Some(true);
                        source_copy[ri].comparison_qty_info =
                            Some(QtyInfo { expected: s_total, actual: t_total });
                    }
                    for &ri in t_rows {
                        target_copy[ri].qty_mismatch_result = Some(true);
                        target_copy[ri].comparison_qty_info =
                            Some(QtyInfo { expected: s_total, actual: t_total });
                    }
                    diff.qty_mismatch.push(QtyMismatchEntry {
                        mpn: mpn.clone(),
                        expected_qty: s_total,
                        actual_qty: t_total,
                        expected_designators: s_rows
                            .iter()
                            .flat_map(|&ri| source_copy[ri].designators.iter().cloned())
                            .collect(),
                        actual_designators: t_rows
                            .iter()
                            .flat_map(|&ri| target_copy[ri].designators.iter().cloned())
                            .collect(),
                        source_row_indices: s_rows
                            .iter()
                            .map(|&ri| source_copy[ri].original_row_idx)
                            .collect(),
                        target_row_indices: t_rows
                            .iter()
                            .map(|&ri| target_copy[ri].original_row_idx)
                            .collect(),
                    });
                }

                // Designator overlap for parts that exist on both sides
                let mut s_des: IndexMap<String, ()> = IndexMap::new();
                for &ri in s_rows {
                    for d in &source_copy[ri].designators {
                        s_des.insert(normalize(d), ());
                    }
                }
                let mut t_des: IndexMap<String, ()> = IndexMap::new();
                for &ri in t_rows {
                    for d in &target_copy[ri].designators {
                        t_des.insert(normalize(d), ());
                    }
                }
                let intersection: Vec<String> =
                    s_des.keys().filter(|d| t_des.contains_key(*d)).cloned().collect();
                let missing_in_target: Vec<String> =
                    s_des.keys().filter(|d| !t_des.contains_key(*d)).cloned().collect();
                let extra_in_target: Vec<String> =
                    t_des.keys().filter(|d| !s_des.contains_key(*d)).cloned().collect();
                if !missing_in_target.is_empty() || !extra_in_target.is_empty() {
                    diff.designator_overlap.push(DesignatorOverlap {
                        mpn,
                        intersection,
                        missing_in_target,
                        extra_in_target,
                    });
                }
            }
        }
    }

    // Extra tagging: in target but NOT in source
    let target_mpn_keys: Vec<String> = target_by_mpn.keys().cloned().collect();
    for mpn in target_mpn_keys {
        if !source_by_mpn.contains_key(&mpn) {
            for &ri in &target_by_mpn[&mpn] {
                target_copy[ri].extra = Some(true);
                diff.extra.push(target_copy[ri].clone());
            }
        }
    }

    // Rows without an MPN cannot be matched by part number. Surface them as
    // missing/extra instead of silently dropping them from the comparison.
    for ri in 0..source_copy.len() {
        if normalize(&source_copy[ri].mpn).is_empty() && source_copy[ri].missing != Some(true) {
            source_copy[ri].missing = Some(true);
            diff.missing.push(source_copy[ri].clone());
        }
    }
    for ri in 0..target_copy.len() {
        if normalize(&target_copy[ri].mpn).is_empty() && target_copy[ri].extra != Some(true) {
            target_copy[ri].extra = Some(true);
            diff.extra.push(target_copy[ri].clone());
        }
    }

    ComparisonOutput { source: source_copy, target: target_copy, diff }
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::OriginalData;

    fn row(mpn: &str, qty: i64, des: &[&str]) -> BomRow {
        BomRow {
            mpn: mpn.to_string(),
            qty,
            designators: des.iter().map(|d| d.to_string()).collect(),
            original_row_idx: qty, // arbitrary unique id
            original_data: Some(OriginalData {
                mpn: mpn.to_string(),
                qty,
                designators: des.iter().map(|d| d.to_string()).collect(),
                description: String::new(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn detects_missing_extra_and_qty_delta() {
        let src = vec![row("A", 5, &["R1"]), row("B", 2, &["R2"]), row("C", 1, &["R3"])];
        let tgt = vec![row("A", 3, &["R1"]), row("C", 1, &["R3"]), row("D", 9, &["R9"])];
        let out = compare(&src, &tgt);

        assert_eq!(out.diff.missing.len(), 1);
        assert_eq!(out.diff.missing[0].mpn, "B");
        assert_eq!(out.diff.extra.len(), 1);
        assert_eq!(out.diff.extra[0].mpn, "D");
        assert_eq!(out.diff.qty_mismatch.len(), 1);
        assert_eq!(out.diff.qty_mismatch[0].mpn, "A");
        assert_eq!(out.diff.qty_mismatch[0].expected_qty, 5);
        assert_eq!(out.diff.qty_mismatch[0].actual_qty, 3);
        // flags on copies
        assert_eq!(out.source[0].qty_mismatch_result, Some(true));
        assert_eq!(out.target[0].qty_mismatch_result, Some(true));
        assert_eq!(out.source[1].missing, Some(true));
        assert_eq!(out.target[2].extra, Some(true));
    }

    #[test]
    fn detects_swaps_by_designator() {
        let src = vec![row("MPN-OLD", 2, &["R1", "R2"])];
        let tgt = vec![row("MPN-NEW", 2, &["R1", "R2"])];
        let out = compare(&src, &tgt);
        assert_eq!(out.diff.swapped.len(), 2); // R1 and R2
        assert_eq!(out.diff.swapped[0].designator, "R1");
        assert_eq!(out.diff.swapped[0].source_mpn, "MPN-OLD");
        assert_eq!(out.diff.swapped[0].target_mpn, "MPN-NEW");
        assert_eq!(out.source[0].swapped_result, Some(true));
        assert_eq!(
            out.source[0].swapped_designators,
            Some(vec!["R1".to_string(), "R2".to_string()])
        );
    }

    #[test]
    fn blank_mpn_rows_surface_as_missing_and_extra() {
        let src = vec![row("", 5, &["R1"])];
        let tgt = vec![row("", 1, &["R1"])];
        let out = compare(&src, &tgt);
        assert_eq!(out.diff.missing.len(), 1);
        assert_eq!(out.diff.extra.len(), 1);
        assert_eq!(out.source[0].missing, Some(true));
        assert_eq!(out.target[0].extra, Some(true));
        assert!(out.diff.qty_mismatch.is_empty());
        // blank MPNs must not be reported as a swap
        assert!(out.diff.swapped.is_empty());
    }

    #[test]
    fn designator_overlap_reports_moved_designators() {
        let src = vec![row("A", 2, &["R1", "R2"])];
        let tgt = vec![row("A", 2, &["R2", "R3"])];
        let out = compare(&src, &tgt);
        assert_eq!(out.diff.designator_overlap.len(), 1);
        let ov = &out.diff.designator_overlap[0];
        assert_eq!(ov.mpn, "A");
        assert_eq!(ov.intersection, vec!["R2"]);
        assert_eq!(ov.missing_in_target, vec!["R1"]);
        assert_eq!(ov.extra_in_target, vec!["R3"]);
    }

    #[test]
    fn swapped_designators_cleared_between_passes() {
        let mut s = row("A", 2, &["R1", "R2"]);
        s.swapped_designators = Some(vec!["R1".to_string()]);
        s.swapped_result = Some(true);
        let out = compare(&[s], &[row("A", 2, &["R1", "R2"])]);
        assert!(out.diff.swapped.is_empty());
        assert!(out.source[0].swapped_designators.as_ref().unwrap().is_empty());
        assert_eq!(out.source[0].swapped_result, Some(false));
    }

    #[test]
    fn duplicates_and_internal_qty_errors_collected() {
        let mut r = row("A", 5, &["R1", "R1"]);
        r.duplicate = true;
        r.qty_mismatch = true;
        let out = compare(&[r.clone()], &[row("A", 5, &["R1"])]);
        assert_eq!(out.diff.duplicates.source.len(), 1);
        assert_eq!(out.diff.internal_qty_errors.source.len(), 1);
    }

    #[test]
    fn input_rows_not_mutated() {
        let src = vec![row("A", 5, &["R1"])];
        let tgt = vec![row("B", 5, &["R2"])];
        let before = (src[0].missing, tgt[0].extra);
        let _ = compare(&src, &tgt);
        assert_eq!(src[0].missing, before.0);
        assert_eq!(tgt[0].extra, before.1);
    }

}
