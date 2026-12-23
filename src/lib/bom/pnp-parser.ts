/**
 * PnP types.
 *
 * Altium text parsing and the PnP-vs-BOM audit were ported to Rust
 * (`src-tauri/src/pnp.rs`); this module keeps the row shape for the UI.
 */

export interface PnPRow {
  designator: string;
  description: string;
  comment?: string;
  layer?: string;
  footprint?: string;
  x?: string;
  y?: string;
  rotation?: string;
}
