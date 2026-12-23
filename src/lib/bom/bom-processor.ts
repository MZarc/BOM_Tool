/**
 * BOM Processor Module (frontend half).
 *
 * Excel parsing, header detection and column auto-mapping were ported to
 * Rust (`src-tauri/src/engine.rs`). What remains here are the designator
 * string tools used by the interactive editing UI: they operate on in-memory
 * React state per user action, and their exact output strings feed the
 * activity log and the exported Excel report — so they intentionally stay in
 * TypeScript to keep that output byte-identical.
 */

import type { MergeRange } from '@/lib/bridge';

export interface BOMRow {
  mpn: string;
  qty: number;
  designators: string[];
  description?: string;
  duplicate?: boolean;
  duplicateDesignators?: Set<string>;
  qtyMismatch?: boolean;
  missing?: boolean;
  extra?: boolean;
  qtyMismatchResult?: boolean;
  swappedResult?: boolean;
  swappedDesignators?: Set<string>;
  comparisonQtyInfo?: { expected: number; actual: number };
  comparisonMPNInfo?: { expected: string; actual: string };
  rawDesignators?: string;
  modifiedFields?: Set<'mpn' | 'qty' | 'designators' | 'description'>;
  originalRowIdx: number;
  originalData?: {
    mpn: string;
    qty: number;
    designators: string[];
    description: string;
  };
}

export interface ColumnMapping {
  mpn: string | null;
  qty: string | null;
  designators: string | null;
  description?: string | null;
}

export interface ParseResult {
  rows: BOMRow[];
  rawData: Record<string, unknown>[]; // Objects with __rowIdx
  rawAOA: unknown[][]; // Original array of arrays
  headerRowIdx: number;
  columnMapping: ColumnMapping;
  needsManualMapping: boolean;
  availableColumns: string[];
  filename: string;
  merges: MergeRange[];
  sheetName?: string;
  buffer?: ArrayBuffer;
}

export class BOMProcessor {
  /**
   * Normalize designator string:
   * - Replace spaces/semicolons with commas
   * - Remove duplicate commas, trim
   */
  static normalizeDesignatorString(input: string): string {
    if (!input) return '';
    return input
      .replace(/\s*;\s*/g, ',')
      .replace(/\n+/g, ',')
      // Smart space split: Only split spaces if preceded by a digit (e.g. "C5 C6" -> "C5, C6")
      // but NOT if preceded by a letter (e.g. "R C 3" stays "R C 3")
      .replace(/(\d)\s+/g, '$1,')
      // Clean up multiple commas, trim
      .replace(/,{2,}/g, ',')
      .replace(/^,|,$/g, '')
      .toUpperCase()
      .trim();
  }

  /**
   * Expand designator strings like "R1-R5", "R1...R5", "R1 to R5", "C001-C010".
   * Preserves leading zeros. Multi-letter prefixes (TR, SW) are treated correctly.
   */
  static expandDesignators(input: string): { expanded: string[]; isExpanded: boolean } {
    if (!input) return { expanded: [], isExpanded: false };
    // Split ONLY by comma to fulfill user request to prioritize commas and preserve spaces
    const parts = input.split(',').map(s => s.trim()).filter(Boolean);
    const expanded: string[] = [];
    let lastPrefix = '';

    for (const part of parts) {
      // 0. Decimal values like "R1.5" are single designators, not ranges
      if (/^[A-Za-z][A-Za-z ]*\d+\.\d+$/.test(part)) {
        const prefixMatch = part.match(/^([A-Za-z][A-Za-z ]*?)(\d+)$/i);
        if (prefixMatch) lastPrefix = prefixMatch[1];
        expanded.push(part);
        continue;
      }
      // 1. Check for ranges like R1-R5, R1 to R5, R C 1-R C 5, etc.
      // Updated regex to support spaces in prefixes (e.g., "R C")
      const rangeMatch = part.match(/^([A-Za-z][A-Za-z ]*?)(\d+)\s*(-|to|\.{1,}|[~\u2013\u2014])\s*(?:[A-Za-z][A-Za-z ]*?)?(\d+)$/i);
      if (rangeMatch) {
        const prefix = rangeMatch[1];
        lastPrefix = prefix;
        const startNumStr = rangeMatch[2];
        const endNumStr = rangeMatch[4];

        const padding = Math.max(startNumStr.length, endNumStr.length);
        const start = Math.min(parseInt(startNumStr, 10), parseInt(endNumStr, 10));
        const end = Math.max(parseInt(startNumStr, 10), parseInt(endNumStr, 10));
        for (let i = start; i <= end; i++) {
          expanded.push(`${prefix}${String(i).padStart(padding, '0')}`);
        }
      }
      // 2. Check for naked numbers (prefix inheritance like R1, 2, 3)
      else if (/^\d+$/.test(part) && lastPrefix) {
        expanded.push(`${lastPrefix}${part}`);
      }
      // 3. Regular designator (store its prefix for later)
      else {
        const prefixMatch = part.match(/^([A-Za-z][A-Za-z ]*?)(\d+)$/i);
        if (prefixMatch) lastPrefix = prefixMatch[1];
        expanded.push(part);
      }
    }
    return { expanded, isExpanded: parts.length !== expanded.length };
  }

  /**
   * Single source of truth for "row quantity does not match its designators".
   * A positive quantity with zero designators is a mismatch too (you cannot
   * place parts that have no reference). Every mode uses this exact rule.
   */
  static isQtyMismatch(qty: number, designators: string[]): boolean {
    return qty !== designators.length;
  }

  /** Find designators that appear more than once within a SINGLE set of rows */
  static findSelfDuplicates(rows: BOMRow[]): Set<string> {
    const counts = new Map<string, number>();
    for (const r of rows) {
      for (const d of r.designators) {
        if (!d) continue;
        const clean = d.trim().toUpperCase();
        counts.set(clean, (counts.get(clean) || 0) + 1);
      }
    }
    const dups = new Set<string>();
    for (const [d, count] of counts.entries()) {
      if (count > 1) dups.add(d);
    }
    return dups;
  }

  /** Recalculate duplicate designators across all rows after an edit */
  static recalculateDuplicates(rows: BOMRow[]): BOMRow[] {
    const globalCounts = new Map<string, number>();
    rows.forEach(r => {
      r.designators.forEach(d => {
        const k = d.trim().toUpperCase();
        if (k) globalCounts.set(k, (globalCounts.get(k) || 0) + 1);
      });
    });

    return rows.map(r => {
      const rowDups = new Set<string>();
      r.designators.forEach(d => {
        const k = d.trim().toUpperCase();
        if (k && (globalCounts.get(k) || 0) > 1) {
          rowDups.add(k);
        }
      });
      return {
        ...r,
        duplicate: rowDups.size > 0,
        duplicateDesignators: rowDups
      };
    });
  }
}
