//! Ply Link: browser native messaging (4-byte little-endian length + UTF-8 JSON, 1 MB host->ext
//! cap) between a browser extension and OpenPly. The host is launched by the browser (Firefox, or a Chromium
//! browser it was registered for); it opens the shared archive (WAL) and the engine, and never
//! sends position-dependent data for a sealed live game.
//!
//! Wire compatibility: the host keeps answering OpenSkak 1.0.0's existing desktop-analyzer
//! protocol (`openskak_desktop`, see openskak `desktop/` and `src/services/desktop-analyzer.ts`)
//! and adds the Ply Link v2 methods from PLAN.md section 3.2. Schemas and golden transcripts live
//! in `spec/link/` and are vendored into OpenSkak.
//!
//! FROZEN CONTRACT: `framing` signatures; message types are owned by lane L and `spec/link/`.
//!
//! Module map:
//!
//! * [`framing`] — the byte format and its limits.
//! * [`protocol`] — every message, validation and frame constructor; mirrors `spec/link/schemas`.
//! * [`server`] — the dispatcher and the [`server::Backend`] seam.
//! * [`backend`] — the shipped backend (archive, engines, sealed store, deep links).
//! * [`manifest`] — host registration for Firefox and the Chromium family (Chrome, Edge, Brave,
//!   Chromium): `openply_link`, plus the `openskak_desktop` alias.
//! * [`host`] — running as the host, from `openply-link` or from the desktop app.
//! * [`logging`] and [`redact`] — the log files of the app and the host, and what they leave out.
//! * [`check`] — the connection check behind Settings.
//! * [`deep_link`] — `openply://` validation and launching.
//! * [`queue_marker`] — the app's analysis-queue snapshot, read for `game.status`.
//! * [`finished`] — `archive.add` entries turned into archive records.
//! * [`fake`] — an in-memory backend for tests and the golden transcripts.

pub mod backend;
pub mod check;
pub mod deep_link;
pub mod fake;
pub mod finished;
pub mod framing;
pub mod host;
pub mod logging;
pub mod manifest;
pub mod protocol;
pub mod queue_marker;
pub mod redact;
pub mod server;

pub use protocol::PROTOCOL_VERSION;
