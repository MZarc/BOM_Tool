/**
 * BOM Comparison types.
 *
 * The O(n) differential engine itself was ported to Rust
 * (`src-tauri/src/compare.rs`); these interfaces describe the shape of its
 * output for the UI and the Excel report writer.
 */

import { BOMRow } from './bom-processor';

export interface QtyMismatchEntry {
  mpn: string;
  expectedQty: number;
  actualQty: number;
  expectedDesignators: string[];
  actualDesignators: string[];
  sourceRowIndices: number[];
  targetRowIndices: number[];
}

export interface DesignatorOverlap {
  mpn: string;
  intersection: string[];
  missingInTarget: string[];
  extraInTarget: string[];
}

export interface SwappedComponent {
  designator: string;
  sourceMPN: string;
  targetMPN: string;
  sourceRowIdx: number;
  targetRowIdx: number;
}

export interface BOMDiff {
  missing: BOMRow[];
  extra: BOMRow[];
  qtyMismatch: QtyMismatchEntry[];
  designatorOverlap: DesignatorOverlap[];
  swapped: SwappedComponent[];
  duplicates: { source: BOMRow[]; target: BOMRow[] };
  internalQtyErrors: { source: BOMRow[]; target: BOMRow[] };
}

export interface ComparisonResults {
  source: BOMRow[];
  target: BOMRow[];
  diff: BOMDiff;
}
