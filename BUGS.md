# Bug Hunt — BOM Tool 2.0.0 (Rust/Tauri port)

Findings from the full-codebase audit performed during the Electron → Rust/Tauri
port. Status legend: **FIXED** = corrected in 2.0.0 · **DOCUMENTED** = behavior
kept as-is deliberately (changing it would alter output the app is built around).

## Fixed

1. **Data corruption — "Sync MPN from Reference"** (`bom-dashboard.tsx`)
   The target rows *array* was indexed with `originalRowIdx` (the Excel row
   number). This overwrote the wrong row whenever the index didn't line up, or
   punched a hole in the array (→ `undefined` row → grid crash). Now resolved
   via `findIndex(r => r.originalRowIdx === …)`, like every other edit path.

2. **Silent export data loss — multi-line headers** (`handleSave` → `getColIndex`)
   Headers are normalized at parse time (`\n` → space, trimmed) but were
   matched against *raw* cell values at export. A header like `"Part\nNumber"`
   never matched, so the column silently exported nothing. Matching now
   normalizes both sides identically.

3. **Analyzer remap dropped `headerRowIdx`** (`confirmAnalyzerMapping`)
   The Reference/Target remap paths passed `headerRowIdx` to the row parser;
   the Analyzer path didn't, producing inconsistent `originalRowIdx` values
   for files without per-row indices. All three paths now pass it.

4. **PnP remap column-key mismatch** (old `pnp-validator` xlsx path)
   PnP workbooks were parsed with `sheet_to_json({range})`, which generates
   `__EMPTY`-style keys, while the mapping dialog offered the *raw* header
   strings. A remapped PnP column could resolve to `undefined` and silently
   produce empty rows. PnP now shares the Rust parse pipeline (sanitized
   header keys + `_COL_n` placeholders), so dialog options and data keys always
   agree. Side benefit: PnP files now also get empty-row filtering.

5. **Analyzer Excel report could contain Comparator activity** (`handleSave`)
   The report used `activities[0]` (unfiltered). After running a comparator
   tool and switching back to the Analyzer, the exported "Analyzer Report"
   could describe comparator actions. Now uses the analyzer-filtered list.

6. **Silent parse failures** — corrupt/unsupported files only hit
   `console.error`; the user saw nothing happen. Uploads in both the dashboard
   and the PnP validator now raise an error modal with the underlying message.

7. **Blocking cert check** (`electron/main.ts` → `src-tauri/src/trust.rs`)
   The trust bootstrapper used `execSync` on the main process (freezing IPC
   while elevated) and flashed a console window on every launch. The Rust port
   runs fully on a background thread with `CREATE_NO_WINDOW`, and stays a
   no-op when no `.pfx` is shipped (the repo has never contained one).

8. **Vulnerable dependency removed** — `xlsx@0.18.5` (SheetJS) has known
   prototype-pollution/ReDoS advisories with no fixed release on npm. All
   spreadsheet *reading* now happens in Rust via calamine, including legacy
   `.xls` (BIFF) — SheetJS is gone from the project entirely.

9. **Universal search crashed the app in PnP mode** (`UniversalSearch.tsx`)
   The dashboard force-cast raw placement rows (`designator`/`description`) to
   `PnPSearchRow` (`pnpDesc`/`bomDesc`/`status`), and the search called
   `r.pnpDesc.toLowerCase()` on `undefined` — any 2-character query with a PnP
   file loaded threw a TypeError that took down the whole React tree (no error
   boundary). Matching is now shape-agnostic: raw placement rows and audit
   results both work.

10. **IPC field-name drift caught during port review** — Rust `serde`
    camelCase renders `source_mpn` as `sourceMpn`, but the UI and the exported
    report read `sourceMPN`/`targetMPN` (swapped-component panel showed
    `undefined`); same class of issue for `comparisonMPNInfo` and `rawAOA`.
    Explicit serde renames now pin the exact wire names the frontend expects.

11. **Dead weight removed** — unused `bg.png` (5.3 MB), `SplashScreen.tsx`,
    `button.tsx`/`card.tsx`/`utils.ts`, `App.css`, `react.svg`, the Quinngothic
    font (only referenced by a dead Tailwind v3 config), leftover vite/electron
    SVGs, and ~13 MB of installer bitmaps that were being copied into the web
    bundle (`public/`). The installer art was resized to the exact NSIS MUI2
    dimensions and moved to `src-tauri/nsis/`.

12. **Inconsistent quantity-mismatch rule** (`bom-processor.ts` + UI paths)
    Parsing treated a positive qty with zero designators as OK, while edits and
    validation flagged it. All paths now use one rule: `qty !== designators.length`
    (`BOMProcessor.isQtyMismatch` in TS, the same check in `engine.rs`).

13. **Stale comparator results and swap-state leakage** (`compare.rs`)
    The diff is now derived live from current rows once comparison has started
    (`hasCompared`), rather than storing a stale snapshot. Comparison copies
    reset `swappedDesignators` on every pass, ignore swaps when either MPN is
    blank, and surface blank-MPN rows as missing/extra. Designator overlap for
    shared MPNs is now reported in the diff shape too.

14. **Header mapping and parsing edge cases** (`engine.rs`)
    Auto-mapping tracks consumed columns (one header cannot fill two roles),
    blocks price/cost columns from matching qty, skips 1-character aliases in
    prefix matching, and requires a real keyword match before trusting a header
    row. Duplicate headers get `_1` suffixes instead of collapsing, thousands
    separators (`1,000`) parse in quantity cells, the footer heuristic that
    dropped sparse valid rows was removed, and decimal designators like `R1.5`
    are no longer split as ranges in `expandDesignators`.

15. **Delimited PnP exports** (`pnp.rs`)
    Altium placement files in tab/comma/semicolon/pipe-delimited form (including
    quoted fields) are now parsed alongside the legacy fixed-width `.txt`
    layout. `.xlsx`/`.xls` workbooks still go through the shared spreadsheet
    pipeline.

## Documented (behavior kept)

- **Certificate auto-trust pattern** — installing a developer certificate into
  the machine *Root* + *TrustedPublisher* stores via UAC elevation is exactly
  what malware does; AV/SmartScreen heuristics may flag the app because of it.
  Kept for parity (dormant without a `.pfx`), but strongly recommended for
  removal in a future release in favor of a real Authenticode signature.
- **Range expansion has no cap** — `R1-R10000000` expands to 10M designators
  in both engines (browser hang in 1.x, memory spike in 2.0). Real BOMs are
  far below this; a cap can be added if needed.
- **`.xls` now parsed by calamine's BIFF reader** instead of SheetJS. Exotic
  legacy files should be smoke-tested; failures surface as an error modal
  (finding 6) rather than silent emptiness. If a specific file fails, a lazy
  SheetJS fallback can be reinstated for `.xls` only.
- **CSV numeric coercion** — the built-in CSV parser converts numeric-looking
  fields to numbers (mirroring SheetJS), including leading-zero loss (`00123`
  → `123`). Quote the field in the source file to keep it text.
- **Merged-cell info** is no longer transmitted (calamine doesn't expose it;
  no UI logic ever read it — it was dead payload in 1.x).
- **ExcelJS export stays in the webview** — the flagship "preserve corporate
  template styles/logos" feature loads and rewrites the user's original
  workbook. No Rust crate replicates ExcelJS's template-preserving mutation
  safely, and rewriting it in raw XML surgery risked the feature itself. It is
  already browser-side code and costs ~0.4 MB gzipped inside the bundle.
- **Designator string tools** (normalize/expand/validate/duplicates) remain in
  TypeScript: they run per user action on in-memory React state, and their
  exact output strings feed the activity log and the exported Excel report.
  Moving them would risk byte-level message drift for zero size/perf gain.
