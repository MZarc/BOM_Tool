<div align="center">

  <img src="public/icon.png" alt="BOM Tool" width="128" />

  # BOM Tool

  **Desktop BOM analysis, comparison and Pick-and-Place validation — rebuilt on Rust + Tauri 2.**

  Local-first. No uploads. No telemetry. No Electron runtime.

  [![Version](https://img.shields.io/badge/version-2.0.0-22d3ee?style=flat-square)](package.json)
  [![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app/)
  [![Rust](https://img.shields.io/badge/Rust-2021-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
  [![React](https://img.shields.io/badge/React-18-61DAFB?style=flat-square&logo=react&logoColor=black)](https://react.dev/)
  [![TypeScript](https://img.shields.io/badge/TypeScript-5-3178C6?style=flat-square&logo=typescript&logoColor=white)](https://www.typescriptlang.org/)
  [![Vite](https://img.shields.io/badge/Vite-5-646CFF?style=flat-square&logo=vite&logoColor=white)](https://vitejs.dev/)
  [![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)

  [![Windows](https://img.shields.io/badge/platform-Windows%20x64-0078D6?style=flat-square&logo=windows&logoColor=white)](#downloads)

</div>

---

## What it does

**BOM Tool** is a desktop app for hardware and SMT engineers who need to get a
bill of materials from a spreadsheet into a trustworthy state — and keep it that
way between revisions.

Open a workbook, let the app find the header row and map the columns, then edit,
normalize and validate in place. Export writes back into the **original workbook**
with ExcelJS, so fonts, fills, merged cells, logos and template layout survive the
round trip.

| Workspace | What it answers |
| :-- | :-- |
| 🗂 **BOM Analyzer** | Is this single BOM internally consistent? |
| ⇄ **Comparator** | What changed between the reference and the new revision? |
| 📍 **PnP Validator** | Does this pick-and-place file match the BOM? |

Everything runs locally. Files are read into memory and never leave the machine.

---

## Version 2.0.0 — Rust + Tauri port

Version 2.0.0 keeps the 1.x UI and workflow intact while replacing the Electron
shell and the spreadsheet/BOM core with **Rust + Tauri 2** (Windows WebView2):

- **Much smaller distribution.** No Chromium, Node.js or Electron runtime is
  bundled. The Windows x64 package is single-digit MB (portable exe, NSIS setup
  and MSI are all around 6–7 MB).
- **Faster startup and lower memory.** Parsing, column mapping, BOM comparison,
  PnP auditing, URL handling and file saving run as native Rust code instead of
  through Electron IPC; the UI runs in the OS-provided WebView2 runtime.
- **Smaller security surface.** Node.js is gone, and the vulnerable `xlsx`
  (SheetJS) dependency is removed. Spreadsheet reading uses Rust `calamine`
  (`.xlsx`, `.xlsm`, `.xlsb`, `.ods`, `.xls`, `.csv`). URLs are scheme-allowlisted
  before opening, and the Rust command surface is minimal.
- **Same features, better fit.** All three workspaces, template-preserving Excel
  export, undo/redo, per-column filters, universal search and the analyzer/
  comparator reports are preserved. The grids now use fixed table columns with
  wrapping designator cells so full designators remain visible without horizontal
  scrolling, and page zoom is native WebView2 zoom so text stays sharp on
  fractional-DPI displays.
- **Cleaner, branded installers.** Custom NSIS artwork/branding and an MSI
  target are generated directly by Tauri.
- **Tested Rust core.** 35 Rust unit tests cover parsing, header mapping, qty
  parsing, comparison, designator overlap and PnP auditing.

A full audit of fixes and remaining documented trade-offs lives in
[BUGS.md](BUGS.md).

---

## Downloads

Get the latest Windows x64 build from the
[**Releases page**](https://github.com/MZarc/BOM_Tool/releases/latest). The
`v2.0.0` release ships three packages:

| Asset | Use it when |
| :-- | :-- |
| **Portable exe** ([BOM.Tool_2.0.0_x64-portable.exe](https://github.com/MZarc/BOM_Tool/releases/download/v2.0.0/BOM.Tool_2.0.0_x64-portable.exe)) | Run straight from a folder/USB stick with no installer. |
| **NSIS setup** ([BOM.Tool_2.0.0_x64-setup.exe](https://github.com/MZarc/BOM_Tool/releases/download/v2.0.0/BOM.Tool_2.0.0_x64-setup.exe)) | Normal per-user install with Start Menu/uninstall entries and a WebView2 bootstrapper if missing. |
| **MSI** ([BOM.Tool_2.0.0_x64_en-US.msi](https://github.com/MZarc/BOM_Tool/releases/download/v2.0.0/BOM.Tool_2.0.0_x64_en-US.msi)) | Managed/silent deployment through Group Policy, Intune, SCCM, etc. |

> **Unsigned build:** no code-signing certificate is configured, so Windows
> SmartScreen may warn on first launch. Choose **More info → Run anyway** if you
> trust the source.

---

## Workspaces

### 🗂 BOM Analyzer

Load one BOM (`.xlsx`, `.xlsm`, `.xlsb`, `.ods`, `.xls`, `.csv`) and clean it up
before it goes anywhere else.

- **Header detection** — scans the first rows for header keywords so title blocks
  and logos above the table don't break the import; weak noise falls back to the
  first plausible row.
- **Automatic column mapping** — recognizes common aliases for MPN, quantity,
  designators and description; each column is used at most once, price/cost
  columns are never mistaken for quantity, and a fallback dialog lets you map or
  re-map manually at any time.
- **Multi-sheet workbooks** — pick the sheet to parse.
- **Editable grid** — edit MPN, qty, description and designators directly.
  Designator edits are split into a clean list and re-checked against the row
  quantity immediately. Designator cells wrap in full; Qty and Status stay compact.
- **History** — every committed edit is a step in the per-file undo/redo stack.
- **Tools**
  - **Normalize** — canonicalizes designator separators/spacing.
  - **Expand** — turns ranges such as `R1-R5` into `R1,R2,R3,R4,R5` (decimal
    designators such as `R1.5` are kept intact).
  - **Validate** — recomputes duplicate designators and quantity mismatches using
    one unified rule: `qty !== designator count`.
- **Per-column filters**, **row search** (`Ctrl/Cmd+F`) and a **status ledger** that
  explains every flagged row.
- **Export** — writes the edited rows back into the original workbook and appends
  an **Analyzer Report** sheet for the last analyzer tool run.

### ⇄ Comparator

Drop a reference BOM and a target BOM. The diff recomputes live from the current
grids once comparison starts, so edits made after opening the report are reflected
immediately — the report panel, status dots and summary counters cannot disagree.

Reported categories:

| Category | Meaning |
| :-- | :-- |
| **Missing** | MPN exists in the reference but not in the target |
| **Extra** | MPN exists in the target but not in the reference |
| **Qty mismatch** | Same MPN, different summed quantity across all rows |
| **Swapped** | Same designator is assigned to a different MPN in each file (blank MPNs ignored) |
| **Duplicate (self)** | The same designator appears more than once within one file |
| **Qty error (self)** | A row's quantity does not equal its designator count |
| **Designator overlap** | Shared MPN whose designator sets differ between files |

Rows without an MPN are surfaced as missing/extra instead of being silently
dropped, and repeated comparisons never accumulate stale swap markers. Also
included: row-level status dots with an explanatory tooltip, **Sync MPN from
reference** for swapped rows, and jump-to-row from the report.

### 📍 PnP Validator

Upload the placement file and the BOM it was generated from.

- **Placement input** — Altium-style `.txt` / `.csv` (tab, comma, semicolon or pipe
  delimited, quoted fields supported) or a spreadsheet (`.xlsx`, `.xls`).
- **BOM input** — the same Rust spreadsheet pipeline as the Analyzer, including
  header detection and column mapping.
- Matching is by **designator** (trimmed, case-insensitive).
- Each designator gets one status:

| Status | Meaning |
| :-- | :-- |
| **Match** | Present in both, and descriptions agree |
| **Mismatch** | Present in both, descriptions differ |
| **Not in BOM** | Placement designator has no BOM entry |
| **Not in PnP** | BOM designator is absent from the placement file |

If the placement file has no description column (or all descriptions are empty), the
description check is skipped and presence alone is validated. Results can be filtered
to mismatches or missing items, and searched.

---

## Export fidelity

Most CSV/XLSX exporters rebuild the sheet from scratch. This one does not:

1. The original file buffer is kept in memory from the moment it is opened.
2. On export, ExcelJS loads that buffer and updates only the mapped cells.
3. Existing styles, merged cells, images and template structure are left untouched.
4. The report sheet (`Analyzer Report` or `Comparison Analysis`) is added or replaced.
5. The workbook is saved through a native save dialog.

If the original buffer is unavailable, the app refuses the export rather than
silently producing a stripped-down file.

---

## Tech stack

| Layer | Choice |
| :-- | :-- |
| Desktop shell | Tauri 2 (Windows WebView2) |
| Core engine | Rust 2021 (`calamine`, `serde`, `indexmap`, `regex`, `rfd`, `open`) |
| UI | React 18 + TypeScript 5 |
| Bundler | Vite 5 |
| Styling | Tailwind CSS 4 |
| Animation | Framer Motion |
| Icons | Lucide React |
| Reading spreadsheets | Rust `calamine` + built-in CSV parser |
| Writing spreadsheets | ExcelJS (template-preserving, in the webview) |
| Installers | Tauri NSIS + MSI bundles |

---

## Project structure

```text
BOM_Tool/
├── src/                         # React/TypeScript frontend (runs in WebView2)
│   ├── components/
│   │   ├── bom-dashboard.tsx    # Analyzer + Comparator workspaces, grids, export
│   │   ├── pnp-validator.tsx    # PnP validation workspace
│   │   └── ui/                  # dialogs, search, filters
│   ├── lib/
│   │   ├── bridge.ts            # Tauri command bridge + legacy window.ipcRenderer shim
│   │   └── bom/
│   │       ├── bom-processor.ts # shared types + designator string tools
│   │       ├── bom-compare.ts   # comparison result types
│   │       └── pnp-parser.ts    # PnP row types
│   ├── App.tsx
│   └── main.tsx
├── src-tauri/                   # Rust backend + Tauri config
│   ├── src/
│   │   ├── engine.rs            # header detection, mapping, row parsing
│   │   ├── compare.rs           # O(n) BOM comparison + designator swaps/overlap
│   │   ├── pnp.rs               # Altium PnP parsing + audit
│   │   ├── excel.rs             # calamine workbook + CSV reading
│   │   ├── commands.rs          # Tauri commands, save dialog, window/URL helpers
│   │   ├── trust.rs             # optional developer-cert bootstrap (dormant)
│   │   └── lib.rs
│   ├── nsis/                    # NSIS installer template + artwork
│   ├── icons/                   # app/installer icons
│   └── tauri.conf.json
├── samples/pnp.xlsx             # sample Altium-style placement export
├── public/icon.png              # app logo
├── BUGS.md                      # audit findings, fixes and known trade-offs
├── package.json
└── vite.config.ts
```

---

## Getting started

**Requirements:** Node.js 18+ and npm 9+, Rust (stable, MSRV 1.77.2; tested with
1.93) with Cargo, and the Tauri prerequisites for Windows (Visual Studio C++
Build Tools + WebView2 runtime). See the
[Tauri prerequisites](https://tauri.app/start/prerequisites/).

```bash
git clone https://github.com/MZarc/BOM_Tool.git
cd BOM_Tool
npm install
npm run app:dev
```

`npm run app:dev` starts the Vite dev server and launches the Tauri app with hot
reload. `npm run dev` runs only the web UI in a browser (Tauri APIs unavailable).

### Scripts

| Command | Does |
| :-- | :-- |
| `npm run app:dev` | Vite dev server + Tauri desktop app |
| `npm run dev` | Vite dev server only (web preview) |
| `npm run build` | `tsc` → Vite production build into `dist/` |
| `npm run app:build` | Production Tauri build + installer bundles |
| `npm run lint` | ESLint, zero warnings allowed |
| `npm run preview` | Preview the built web assets |

### Tests

```bash
cargo test --manifest-path src-tauri/Cargo.toml
npx tsc --noEmit
npm run lint
```

### Build & release

```bash
# Build the portable exe and both Windows installer formats
npx tauri build --bundles nsis,msi
```

Outputs:

```text
src-tauri/target/release/
├── bom-tool.exe                         # portable executable (renamed on release)
└── bundle/
    ├── nsis/BOM Tool_2.0.0_x64-setup.exe
    └── msi/BOM Tool_2.0.0_x64_en-US.msi
```

The portable executable is `src-tauri/target/release/bom-tool.exe`; the published
release ships it as `BOM.Tool_2.0.0_x64-portable.exe` alongside the setup exe and
MSI (GitHub replaces spaces in uploaded asset names with dots).

---

## Keyboard

| Shortcut | Action |
| :-- | :-- |
| `Ctrl/Cmd + F` | Universal search for the active workspace |

Undo/redo are available from the toolbar buttons next to the file name; history is
kept per file.

---

## Notes and limitations

- **Unsigned build.** No code-signing certificate is configured, so Windows
  SmartScreen may warn on first launch.
- **Fixed window.** The window opens maximized and resizing is disabled by design.
- **Optional certificate bootstrap.** `src-tauri/src/trust.rs` checks for
  `Meet_Mistry_cert.pfx` and, only if the file is present, asks for elevation to
  add it to the Windows Root and TrustedPublisher stores. The certificate is not
  included in this repository (`.pfx` is git-ignored) nor in the published
  installer; the module is a no-op on stock builds. See [BUGS.md](BUGS.md) for why
  this legacy pattern is a removal candidate.
- **Deterministic validation.** Checks are deterministic string/number logic over
  the parsed rows; the app does not consult external part databases.
- **Known trade-offs.** CSV numeric coercion, uncapped range expansion, merged-cell
  metadata, `.xls` parsing and the ExcelJS/TS boundaries are documented in
  [BUGS.md](BUGS.md).

---

## License

MIT © 2026 Meet Mistry — see [LICENSE](LICENSE).

<div align="center">
  <sub>Built for hardware teams that would rather catch the mistake before the board is fabricated.</sub>
</div>
