/**
 * Tauri bridge — replaces the Electron preload/contextBridge layer.
 *
 * Keeps the legacy `window.ipcRenderer` surface intact so existing call
 * sites work unchanged, maps channels to Rust commands, hydrates Rust rows
 * (Sets travel as arrays over IPC), and installs a window-drag shim that
 * replicates Electron's `-webkit-app-region` CSS behaviour (WebView2 does
 * not implement it).
 */
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { BOMRow, ColumnMapping, ParseResult } from '@/lib/bom/bom-processor';
import type { BOMDiff } from '@/lib/bom/bom-compare';

// ─── Types mirroring the Rust structs ────────────────────────────────────────

export interface MergeRange {
  s: { r: number; c: number };
  e: { r: number; c: number };
}

/** BOMRow as it crosses IPC: Sets are plain arrays. */
export interface RustBOMRow {
  mpn: string;
  qty: number;
  designators: string[];
  description: string;
  duplicate: boolean;
  duplicateDesignators?: string[];
  qtyMismatch: boolean;
  missing?: boolean;
  extra?: boolean;
  qtyMismatchResult?: boolean;
  swappedResult?: boolean;
  swappedDesignators?: string[];
  comparisonQtyInfo?: { expected: number; actual: number };
  comparisonMPNInfo?: { expected: string; actual: string };
  rawDesignators?: string;
  modifiedFields?: string[];
  originalRowIdx: number;
  originalData?: { mpn: string; qty: number; designators: string[]; description: string };
}

export interface RustParseResult {
  rows: RustBOMRow[];
  rawData: Record<string, unknown>[];
  rawAOA: unknown[][];
  headerRowIdx: number;
  columnMapping: ColumnMapping;
  needsManualMapping: boolean;
  availableColumns: string[];
  filename: string;
  merges: MergeRange[];
  sheetName?: string;
}

export interface RustComparisonOutput {
  source: RustBOMRow[];
  target: RustBOMRow[];
  diff: BOMDiff;
}

// ─── BOMRow hydration (Rust arrays ↔ TS Sets) ────────────────────────────────

export function hydrateRow(r: RustBOMRow): BOMRow {
  const { duplicateDesignators, swappedDesignators, modifiedFields, ...rest } = r;
  return {
    ...rest,
    duplicateDesignators: duplicateDesignators ? new Set(duplicateDesignators) : undefined,
    swappedDesignators: swappedDesignators ? new Set(swappedDesignators) : undefined,
    modifiedFields: modifiedFields
      ? new Set(modifiedFields) as Set<'mpn' | 'qty' | 'designators' | 'description'>
      : undefined,
  };
}

export const hydrateRows = (rows: RustBOMRow[]): BOMRow[] => rows.map(hydrateRow);

export function dehydrateRows(rows: BOMRow[]): RustBOMRow[] {
  return rows.map((r) => ({
    ...(r as unknown as RustBOMRow),
    duplicateDesignators: r.duplicateDesignators ? [...r.duplicateDesignators] : undefined,
    swappedDesignators: r.swappedDesignators ? [...r.swappedDesignators] : undefined,
    modifiedFields: r.modifiedFields ? [...r.modifiedFields] : undefined,
  }));
}

export function hydrateParseResult(r: RustParseResult, buffer: ArrayBuffer): ParseResult {
  return {
    ...r,
    rows: hydrateRows(r.rows),
    buffer,
    sheetName: r.sheetName,
  };
}

// ─── Base64 helpers (binary IPC payloads) ────────────────────────────────────

export function bytesToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  let bin = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    bin += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(bin);
}

// ─── Workbook loading (Rust engine; SheetJS only for legacy .xls) ────────────

export interface LoadedWorkbook {
  sheetNames: string[];
  parse: (sheetName: string) => Promise<RustParseResult>;
}

/**
 * Loads a workbook's sheet list + a per-sheet parser. Everything — including
 * legacy .xls — is parsed by the Rust engine (calamine supports xlsx/xlsm/
 * xlsb/ods/xls natively; CSV has a small built-in parser).
 */
export async function loadWorkbook(file: File, buffer: ArrayBuffer): Promise<LoadedWorkbook> {
  const payload = bytesToBase64(buffer);
  const sheetNames = await invoke<string[]>('wb_list_sheets', { payload, filename: file.name });
  return {
    sheetNames,
    parse: (sheetName) =>
      invoke<RustParseResult>('wb_parse_bom', { payload, filename: file.name, sheetName }),
  };
}

// ─── Legacy IPC shim (window.ipcRenderer) ────────────────────────────────────

declare global {
  interface Window {
    ipcRenderer: {
      on(channel: string, listener: (...args: any[]) => void): () => void;
      off(channel: string, listener: (...args: any[]) => void): void;
      send(channel: string, ...args: any[]): void;
      invoke(channel: string, ...args: any[]): Promise<any>;
    };
  }
}

window.ipcRenderer = {
  invoke(channel, ...args) {
    if (channel === 'save-excel') {
      return (async () => {
        const { buffer, filename } = args[0] as { buffer: ArrayBuffer | Blob; filename: string };
        const ab =
          buffer instanceof ArrayBuffer ? buffer : await new Response(buffer).arrayBuffer();
        return invoke('save_excel', { payload: bytesToBase64(ab), filename });
      })();
    }
    if (channel === 'open-url') {
      return invoke('open_url', { url: String(args[0]) }).catch(() => undefined);
    }
    return Promise.reject(new Error(`Unknown IPC channel: ${channel}`));
  },
  send(channel) {
    if (channel === 'window-minimize') void getCurrentWindow().minimize();
    else if (channel === 'window-close') void getCurrentWindow().close();
  },
  // 'main-process-message' was an Electron main-process debug ping; dropped in
  // 2.0. Kept as a no-op for compatibility.
  on() {
    return () => {};
  },
  off() {},
};

// ─── Window drag-region shim ─────────────────────────────────────────────────
// WebView2 ignores `-webkit-app-region`, so replicate Electron's semantics
// using the existing .drag/.no-drag classes: mousedown on a .drag element
// (unless it sits inside .no-drag) starts a window drag.
document.addEventListener('mousedown', (e) => {
  const target = e.target as HTMLElement | null;
  if (!target || typeof target.closest !== 'function') return;
  if (target.closest('.no-drag')) return;
  if (target.closest('.drag')) {
    e.preventDefault();
    void getCurrentWindow().startDragging();
  }
});
