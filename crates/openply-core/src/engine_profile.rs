//! Engine profile stamp. Every stored analysis carries the profile that produced it, so results
//! from different engines, networks or settings are never silently mixed. Field names and JSON
//! shape match OpenSkak's `EngineProfile` so stamps cross Ply Link unchanged.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Wasm,
    Desktop,
    /// Legacy or provider-unknown remote evaluation.
    Cloud,
    /// Lichess `/api/cloud-eval`, with the response's real search depth.
    Lichess,
    /// chessdb.cn `querypv`, with the response's real search depth.
    Cdb,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineProfile {
    pub id: String,
    pub version: String,
    pub weights_hash: String,
    pub backend: Backend,
    pub threads: u16,
    pub hash_mb: u32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub skill_limit: Option<u8>,
    pub ep_curve_version: String,
    pub protocol_version: u16,
}
