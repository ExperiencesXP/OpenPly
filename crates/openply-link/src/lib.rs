//! Ply Link: Firefox native messaging (4-byte little-endian length + UTF-8 JSON, 1 MB host->ext
//! cap) between OpenSkak and OpenPly. The host is launched by Firefox; it opens the shared archive
//! (WAL) and the engine, and never sends position-dependent data for a sealed live game.
//!
//! Wire compatibility: the host keeps answering OpenSkak 1.0.0's existing desktop-analyzer
//! protocol (`openskak_desktop`, see openskak `desktop/` and `src/services/desktop-analyzer.ts`)
//! and adds the Ply Link v2 methods from PLAN.md section 3.2. Schemas and golden transcripts live
//! in `spec/link/` and are vendored into OpenSkak.
//!
//! FROZEN CONTRACT: `framing` signatures; message types are owned by lane L and `spec/link/`.

pub mod framing;
pub mod manifest;
pub mod protocol;
pub mod server;
