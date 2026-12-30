//! Safe optional UCI engine settings: a local Syzygy tablebase folder and a small curated
//! allow-list of extra UCI options.
//!
//! Security boundary:
//! - Options are strictly allow-listed by canonical name *and* expected UCI type (`spin`, `check`,
//!   or `combo`). Options that run commands, write files, or load external programs/networks (such
//!   as `Debug Log File`, `EvalFile`, `WeightsFile`, `BookFile`, or arbitrary engine `string` /
//!   `button` options) can never be offered or applied here.
//! - Every extra option is shown only when the active engine advertises it during its `uci`
//!   handshake, and every value is validated against the bounds or choices that engine reported.
//! - `SyzygyPath` is handled separately: only absolute directory paths without control characters
//!   are accepted, the folder is checked for `.rtbw` / `.rtbz` tablebase files, and `SyzygyPath`
//!   is sent only to engines that advertise `option name SyzygyPath type string` when the folder
//!   is ready.
//! - Any active Syzygy folder or non-default evaluation-affecting UCI option contributes to a
//!   deterministic fingerprint folded into the engine identity's `weights_hash`, so cached local
//!   and per-game evaluations from different engine settings are never silently mixed.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AllowedKind {
    Spin,
    Check,
    Combo,
}

#[derive(Debug, Clone, Copy)]
struct AllowedOptionDef {
    name: &'static str,
    kind: AllowedKind,
    /// Whether changing this option from its engine default can alter position evaluations
    /// (requiring separate cache isolation so results are never mixed silently).
    affects_eval: bool,
}

/// Curated allow-list of safe extra UCI options. Order here defines display order in Settings.
const ALLOWED_EXTRA_OPTIONS: &[AllowedOptionDef] = &[
    AllowedOptionDef {
        name: "SyzygyProbeDepth",
        kind: AllowedKind::Spin,
        affects_eval: true,
    },
    AllowedOptionDef {
        name: "SyzygyProbeLimit",
        kind: AllowedKind::Spin,
        affects_eval: true,
    },
    AllowedOptionDef {
        name: "Syzygy50MoveRule",
        kind: AllowedKind::Check,
        affects_eval: true,
    },
    AllowedOptionDef {
        name: "Contempt",
        kind: AllowedKind::Spin,
        affects_eval: true,
    },
    AllowedOptionDef {
        name: "Analysis Contempt",
        kind: AllowedKind::Combo,
        affects_eval: true,
    },
    AllowedOptionDef {
        name: "Move Overhead",
        kind: AllowedKind::Spin,
        affects_eval: false,
    },
    AllowedOptionDef {
        name: "Slow Mover",
        kind: AllowedKind::Spin,
        affects_eval: false,
    },
];

/// Look up an allow-listed extra UCI option by name (case-insensitive).
fn find_allowed(name: &str) -> Option<&'static AllowedOptionDef> {
    let trimmed = name.trim();
    ALLOWED_EXTRA_OPTIONS
        .iter()
        .find(|def| def.name.eq_ignore_ascii_case(trimmed))
}

/// Whether `name` is in the curated allow-list of safe extra UCI options.
pub fn is_allowed_extra_option(name: &str) -> bool {
    find_allowed(name).is_some()
}

/// Canonical casing of an allow-listed extra UCI option name, or `None` if not allowed.
pub fn canonical_extra_option_name(name: &str) -> Option<&'static str> {
    find_allowed(name).map(|def| def.name)
}

/// One allow-listed extra UCI option as reported by a specific engine during its `uci` handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UciOptionSpec {
    Spin {
        /// Canonical option name (for settings storage and UI mapping).
        name: String,
        /// Exact spelling reported by the engine (for `setoption name ...`).
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wire_name: Option<String>,
        default: i64,
        min: i64,
        max: i64,
        affects_eval: bool,
    },
    Check {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wire_name: Option<String>,
        default: bool,
        affects_eval: bool,
    },
    Combo {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        wire_name: Option<String>,
        default: String,
        vars: Vec<String>,
        affects_eval: bool,
    },
}

impl UciOptionSpec {
    pub fn name(&self) -> &str {
        match self {
            UciOptionSpec::Spin { name, .. }
            | UciOptionSpec::Check { name, .. }
            | UciOptionSpec::Combo { name, .. } => name,
        }
    }

    /// Exact UCI `setoption name` string reported by the engine (falling back to canonical name).
    pub fn wire_name(&self) -> &str {
        match self {
            UciOptionSpec::Spin {
                name, wire_name, ..
            }
            | UciOptionSpec::Check {
                name, wire_name, ..
            }
            | UciOptionSpec::Combo {
                name, wire_name, ..
            } => wire_name.as_deref().unwrap_or(name),
        }
    }

    pub fn affects_eval(&self) -> bool {
        match self {
            UciOptionSpec::Spin { affects_eval, .. }
            | UciOptionSpec::Check { affects_eval, .. }
            | UciOptionSpec::Combo { affects_eval, .. } => *affects_eval,
        }
    }

    pub fn default_string(&self) -> String {
        match self {
            UciOptionSpec::Spin { default, .. } => default.to_string(),
            UciOptionSpec::Check { default, .. } => {
                if *default {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            UciOptionSpec::Combo { default, .. } => default.clone(),
        }
    }
}

/// Safe optional capabilities reported by one UCI engine during its `uci` handshake.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCapabilities {
    /// Whether the engine advertised `option name SyzygyPath type string`.
    pub supports_syzygy: bool,
    /// Exact spelling of `SyzygyPath` reported by the engine.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub syzygy_wire_name: Option<String>,
    /// Curated allow-listed extra UCI options offered by this engine, in display order.
    pub extra_options: Vec<UciOptionSpec>,
}

impl EngineCapabilities {
    /// Inspect one UCI `option` declaration and record it if it is `SyzygyPath` or in the
    /// allow-list with a matching UCI type and valid bounds.
    pub fn record_uci_option(
        &mut self,
        name: &str,
        kind: &str,
        default: Option<&str>,
        min: Option<i64>,
        max: Option<i64>,
        vars: &[String],
    ) {
        let name_trimmed = name.trim();
        if name_trimmed.is_empty() || name_trimmed.chars().any(char::is_control) {
            return;
        }
        if name_trimmed.eq_ignore_ascii_case("SyzygyPath") && kind == "string" {
            self.supports_syzygy = true;
            self.syzygy_wire_name = Some(name_trimmed.to_string());
            return;
        }
        let Some(def) = find_allowed(name_trimmed) else {
            return;
        };
        let wire_name = (name_trimmed != def.name).then(|| name_trimmed.to_string());
        let spec = match (def.kind, kind) {
            (AllowedKind::Spin, "spin") => {
                let (Some(min), Some(max)) = (min, max) else {
                    return;
                };
                if min > max {
                    return;
                }
                let default = default
                    .and_then(|raw| raw.trim().parse::<i64>().ok())
                    .map(|val| val.clamp(min, max))
                    .unwrap_or(min);
                UciOptionSpec::Spin {
                    name: def.name.to_string(),
                    wire_name,
                    default,
                    min,
                    max,
                    affects_eval: def.affects_eval,
                }
            }
            (AllowedKind::Check, "check") => {
                let default = default
                    .map(|raw| raw.trim().eq_ignore_ascii_case("true"))
                    .unwrap_or(false);
                UciOptionSpec::Check {
                    name: def.name.to_string(),
                    wire_name,
                    default,
                    affects_eval: def.affects_eval,
                }
            }
            (AllowedKind::Combo, "combo") => {
                let mut clean_vars = Vec::new();
                for choice in vars {
                    let choice = choice.trim();
                    if !choice.is_empty()
                        && !choice.chars().any(char::is_control)
                        && !clean_vars
                            .iter()
                            .any(|existing: &String| existing == choice)
                    {
                        clean_vars.push(choice.to_string());
                    }
                }
                if clean_vars.is_empty() {
                    return;
                }
                let default = default
                    .map(str::trim)
                    .and_then(|d| {
                        clean_vars
                            .iter()
                            .find(|v| v.eq_ignore_ascii_case(d))
                            .cloned()
                    })
                    .unwrap_or_else(|| clean_vars[0].clone());
                UciOptionSpec::Combo {
                    name: def.name.to_string(),
                    wire_name,
                    default,
                    vars: clean_vars,
                    affects_eval: def.affects_eval,
                }
            }
            _ => return,
        };

        if let Some(existing) = self
            .extra_options
            .iter_mut()
            .find(|opt| opt.name() == def.name)
        {
            *existing = spec;
        } else {
            self.extra_options.push(spec);
            // Keep canonical display order from ALLOWED_EXTRA_OPTIONS.
            self.extra_options.sort_by_key(|opt| {
                ALLOWED_EXTRA_OPTIONS
                    .iter()
                    .position(|entry| entry.name == opt.name())
                    .unwrap_or(usize::MAX)
            });
        }
    }

    /// Find an offered extra option by name (case-insensitive).
    pub fn option(&self, name: &str) -> Option<&UciOptionSpec> {
        let canonical = canonical_extra_option_name(name)?;
        self.extra_options
            .iter()
            .find(|spec| spec.name() == canonical)
    }

    pub fn syzygy_option_name(&self) -> &str {
        self.syzygy_wire_name.as_deref().unwrap_or("SyzygyPath")
    }
}

/// Checked state of the user's optional local Syzygy tablebase folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SyzygyFolderStatus {
    /// No local Syzygy folder is configured.
    #[default]
    Unset,
    /// Configured path does not exist or is not a readable directory.
    Missing,
    /// Directory exists, but contains no Syzygy tablebase files (`.rtbw` or `.rtbz`).
    Empty,
    /// Directory exists and contains at least one `.rtbw` or `.rtbz` tablebase file.
    Ready { wdl_files: usize, dtz_files: usize },
}

/// Validate the shape of a user-entered Syzygy folder path before saving.
/// Empty/whitespace clears the setting (`Ok(None)`). Control characters, relative paths, and paths
/// pointing to an existing regular file are rejected. Missing or empty directories are accepted
/// here and clearly reported via [`check_syzygy_folder`].
pub fn validate_syzygy_path_input(raw: &str) -> std::result::Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_control) {
        return Err("the Syzygy folder path cannot contain control characters".to_string());
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err("enter an absolute path to a Syzygy tablebase folder".to_string());
    }
    if path.is_file() {
        return Err("choose a folder, not a file, for Syzygy tablebases".to_string());
    }
    Ok(Some(trimmed.to_string()))
}

/// Inspect the configured local Syzygy folder without recursing or reading tablebase contents.
pub fn check_syzygy_folder(raw: Option<&str>) -> SyzygyFolderStatus {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return SyzygyFolderStatus::Unset;
    };
    if trimmed.chars().any(char::is_control) {
        return SyzygyFolderStatus::Missing;
    }
    let path = Path::new(trimmed);
    let Ok(entries) = std::fs::read_dir(path) else {
        return SyzygyFolderStatus::Missing;
    };
    let mut wdl_files = 0usize;
    let mut dtz_files = 0usize;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(ext) = Path::new(&name).extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if ext.eq_ignore_ascii_case("rtbw") {
            wdl_files += 1;
        } else if ext.eq_ignore_ascii_case("rtbz") {
            dtz_files += 1;
        }
    }
    if wdl_files == 0 && dtz_files == 0 {
        SyzygyFolderStatus::Empty
    } else {
        SyzygyFolderStatus::Ready {
            wdl_files,
            dtz_files,
        }
    }
}

/// Deterministic lightweight digest of the `.rtbw`/`.rtbz` files present in `path` (names and byte
/// lengths only, never hashing multi-gigabyte file bodies). Returns `None` if the folder is not
/// ready.
pub fn syzygy_folder_signature(path: &Path) -> Option<String> {
    let entries = std::fs::read_dir(path).ok()?;
    let mut items: Vec<(String, u64)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".rtbw") || name.ends_with(".rtbz") {
            items.push((name, meta.len()));
        }
    }
    if items.is_empty() {
        return None;
    }
    items.sort();
    let mut hasher = Sha256::new();
    for (name, len) in items {
        hasher.update(name.as_bytes());
        hasher.update(b"=");
        hasher.update(len.to_le_bytes());
        hasher.update(b"\n");
    }
    let digest = hasher.finalize();
    Some(hex_prefix(&digest, 8))
}

/// Validate a user-supplied value against one engine-reported [`UciOptionSpec`], returning its
/// canonical normalized wire value.
pub fn validate_option_value(
    spec: &UciOptionSpec,
    raw: &str,
) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(format!(
            "UCI option {} cannot contain control characters",
            spec.name()
        ));
    }
    match spec {
        UciOptionSpec::Spin { name, min, max, .. } => {
            let value = trimmed.parse::<i64>().map_err(|_| {
                format!("UCI option {name} must be a whole number between {min} and {max}")
            })?;
            if value < *min || value > *max {
                return Err(format!(
                    "UCI option {name} must be between {min} and {max} (got {value})"
                ));
            }
            Ok(value.to_string())
        }
        UciOptionSpec::Check { name, .. } => {
            if trimmed.eq_ignore_ascii_case("true") {
                Ok("true".to_string())
            } else if trimmed.eq_ignore_ascii_case("false") {
                Ok("false".to_string())
            } else {
                Err(format!("UCI option {name} must be true or false"))
            }
        }
        UciOptionSpec::Combo { name, vars, .. } => vars
            .iter()
            .find(|choice| choice.eq_ignore_ascii_case(trimmed))
            .cloned()
            .ok_or_else(|| format!("UCI option {name} must be one of: {}", vars.join(", "))),
    }
}

/// Effective UCI `setoption` pairs and evaluation cache fingerprint for one engine start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedEngineOptions {
    /// Safe, validated `(wire_name, value)` pairs to send to the engine.
    pub setoptions: Vec<(String, String)>,
    /// Present whenever Syzygy is active or any non-default evaluation-affecting option is set.
    /// Folded into `EngineIdentity::weights_hash` so caches never silently mix evaluations.
    pub eval_fingerprint: Option<String>,
}

/// Resolve the user's configured Syzygy folder and extra UCI options against what this specific
/// engine actually supports and reported during its `uci` handshake.
pub fn resolve_engine_options(
    capabilities: &EngineCapabilities,
    syzygy_path: Option<&str>,
    overrides: &BTreeMap<String, String>,
) -> ResolvedEngineOptions {
    let mut setoptions = Vec::new();
    let mut eval_parts: Vec<(String, String)> = Vec::new();

    if capabilities.supports_syzygy
        && let Some(raw) = syzygy_path
        && let Ok(Some(valid_path)) = validate_syzygy_path_input(raw)
        && let Some(sig) = syzygy_folder_signature(Path::new(&valid_path))
    {
        setoptions.push((capabilities.syzygy_option_name().to_string(), valid_path));
        eval_parts.push(("syzygy".to_string(), sig));
    }

    for spec in &capabilities.extra_options {
        let Some(raw) = overrides
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(spec.name()))
            .map(|(_, value)| value)
        else {
            continue;
        };
        let Ok(normalized) = validate_option_value(spec, raw) else {
            continue;
        };
        if normalized == spec.default_string() {
            continue;
        }
        setoptions.push((spec.wire_name().to_string(), normalized.clone()));
        if spec.affects_eval() {
            eval_parts.push((spec.name().to_ascii_lowercase(), normalized));
        }
    }

    let eval_fingerprint = if eval_parts.is_empty() {
        None
    } else {
        eval_parts.sort();
        let mut hasher = Sha256::new();
        for (key, value) in eval_parts {
            hasher.update(key.as_bytes());
            hasher.update(b"=");
            hasher.update(value.as_bytes());
            hasher.update(b"\n");
        }
        let digest = hasher.finalize();
        Some(hex_prefix(&digest, 8))
    };

    ResolvedEngineOptions {
        setoptions,
        eval_fingerprint,
    }
}

/// Append `eval_fingerprint` to a binary/weights digest when present; leave untouched otherwise.
pub fn combine_weights_hash(base_hash: &str, eval_fingerprint: Option<&str>) -> String {
    match eval_fingerprint {
        Some(fp) if !fp.is_empty() => format!("{base_hash}+opts:{fp}"),
        _ => base_hash.to_string(),
    }
}

/// The options part of a weights hash or profile key made by [`combine_weights_hash`]; empty when
/// the engine ran with its defaults.
pub fn eval_fingerprint_of(key: &str) -> &str {
    key.rsplit_once("+opts:").map_or("", |(_, options)| options)
}

fn hex_prefix(bytes: &[u8], count: usize) -> String {
    let mut out = String::with_capacity(count * 2);
    for byte in bytes.iter().take(count) {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stockfish_caps() -> EngineCapabilities {
        let mut caps = EngineCapabilities::default();
        // Dangerous and managed options must be ignored completely.
        caps.record_uci_option("Debug Log File", "string", Some(""), None, None, &[]);
        caps.record_uci_option("EvalFile", "string", Some("nn.nnue"), None, None, &[]);
        caps.record_uci_option("WeightsFile", "string", Some("net.pb"), None, None, &[]);
        caps.record_uci_option("BookFile", "string", Some("book.bin"), None, None, &[]);
        caps.record_uci_option("Threads", "spin", Some("1"), Some(1), Some(512), &[]);
        caps.record_uci_option("Hash", "spin", Some("16"), Some(1), Some(33554432), &[]);
        caps.record_uci_option("Clear Hash", "button", None, None, None, &[]);
        // Type-mismatch attack: an allow-listed name declared as `string` must be ignored.
        caps.record_uci_option("Contempt", "string", Some("echo hi"), None, None, &[]);
        // Safe allow-listed options.
        caps.record_uci_option("SyzygyPath", "string", Some("<empty>"), None, None, &[]);
        caps.record_uci_option(
            "SyzygyProbeDepth",
            "spin",
            Some("1"),
            Some(1),
            Some(100),
            &[],
        );
        caps.record_uci_option("Syzygy50MoveRule", "check", Some("true"), None, None, &[]);
        caps.record_uci_option("SyzygyProbeLimit", "spin", Some("7"), Some(0), Some(7), &[]);
        caps.record_uci_option(
            "Move Overhead",
            "spin",
            Some("10"),
            Some(0),
            Some(5000),
            &[],
        );
        caps.record_uci_option(
            "Analysis Contempt",
            "combo",
            Some("Both"),
            None,
            None,
            &["Off".into(), "White".into(), "Black".into(), "Both".into()],
        );
        caps
    }

    #[test]
    fn allow_list_excludes_dangerous_and_managed_options() {
        let caps = stockfish_caps();
        assert!(caps.supports_syzygy);
        let names: Vec<&str> = caps.extra_options.iter().map(UciOptionSpec::name).collect();
        assert_eq!(
            names,
            vec![
                "SyzygyProbeDepth",
                "SyzygyProbeLimit",
                "Syzygy50MoveRule",
                "Analysis Contempt",
                "Move Overhead",
            ]
        );
        for forbidden in [
            "Debug Log File",
            "EvalFile",
            "EvalFileSmall",
            "WeightsFile",
            "BookFile",
            "OwnBook",
            "Threads",
            "Hash",
            "MultiPV",
            "SyzygyPath",
        ] {
            assert!(!is_allowed_extra_option(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn validates_spin_check_and_combo_against_engine_limits() {
        let caps = stockfish_caps();
        let depth = caps.option("SyzygyProbeDepth").unwrap();
        assert_eq!(validate_option_value(depth, "10").unwrap(), "10");
        assert!(validate_option_value(depth, "0").is_err());
        assert!(validate_option_value(depth, "101").is_err());
        assert!(validate_option_value(depth, "abc").is_err());

        let rule = caps.option("Syzygy50MoveRule").unwrap();
        assert_eq!(validate_option_value(rule, "FALSE").unwrap(), "false");
        assert!(validate_option_value(rule, "yes").is_err());

        let contempt = caps.option("Analysis Contempt").unwrap();
        assert_eq!(validate_option_value(contempt, "white").unwrap(), "White");
        assert!(validate_option_value(contempt, "Invalid").is_err());
    }

    #[test]
    fn syzygy_folder_check_reports_unset_missing_empty_and_ready() {
        assert_eq!(check_syzygy_folder(None), SyzygyFolderStatus::Unset);
        assert_eq!(check_syzygy_folder(Some("  ")), SyzygyFolderStatus::Unset);

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        assert_eq!(
            check_syzygy_folder(Some(&missing.to_string_lossy())),
            SyzygyFolderStatus::Missing
        );

        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        std::fs::write(empty.join("README.txt"), b"not tablebases").unwrap();
        assert_eq!(
            check_syzygy_folder(Some(&empty.to_string_lossy())),
            SyzygyFolderStatus::Empty
        );

        std::fs::write(empty.join("KQvK.rtbw"), b"wdl").unwrap();
        std::fs::write(empty.join("KQvK.rtbz"), b"dtz").unwrap();
        assert_eq!(
            check_syzygy_folder(Some(&empty.to_string_lossy())),
            SyzygyFolderStatus::Ready {
                wdl_files: 1,
                dtz_files: 1
            }
        );
    }

    #[test]
    fn syzygy_path_input_rejects_relative_files_and_control_characters() {
        assert_eq!(validate_syzygy_path_input("  ").unwrap(), None);
        assert!(validate_syzygy_path_input("relative/syzygy").is_err());
        assert!(validate_syzygy_path_input("C:\\tb\nsetoption name EvalFile value x").is_err());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-a-dir.rtbw");
        std::fs::write(&file, b"x").unwrap();
        assert!(validate_syzygy_path_input(&file.to_string_lossy()).is_err());
        assert_eq!(
            validate_syzygy_path_input(&dir.path().to_string_lossy()).unwrap(),
            Some(dir.path().to_string_lossy().into_owned())
        );
    }

    #[test]
    fn eval_fingerprint_changes_for_syzygy_and_eval_options_but_not_defaults_or_overhead() {
        let caps = stockfish_caps();
        let defaults = resolve_engine_options(&caps, None, &BTreeMap::new());
        assert!(defaults.setoptions.is_empty());
        assert_eq!(defaults.eval_fingerprint, None);
        assert_eq!(
            combine_weights_hash("abc", defaults.eval_fingerprint.as_deref()),
            "abc"
        );

        // Move Overhead does not affect depth-based evaluations.
        let overhead = resolve_engine_options(
            &caps,
            None,
            &BTreeMap::from([("Move Overhead".into(), "50".into())]),
        );
        assert_eq!(
            overhead.setoptions,
            vec![("Move Overhead".into(), "50".into())]
        );
        assert_eq!(overhead.eval_fingerprint, None);

        // Setting an option to its default produces no setoption and no fingerprint change.
        let explicit_default = resolve_engine_options(
            &caps,
            None,
            &BTreeMap::from([("SyzygyProbeDepth".into(), "1".into())]),
        );
        assert!(explicit_default.setoptions.is_empty());
        assert_eq!(explicit_default.eval_fingerprint, None);

        // Changing an eval-affecting option changes the fingerprint.
        let rule_off = resolve_engine_options(
            &caps,
            None,
            &BTreeMap::from([("Syzygy50MoveRule".into(), "false".into())]),
        );
        assert_eq!(
            rule_off.setoptions,
            vec![("Syzygy50MoveRule".into(), "false".into())]
        );
        assert!(rule_off.eval_fingerprint.is_some());

        // Ready Syzygy folder sends SyzygyPath and changes the fingerprint; empty folder does not.
        let dir = tempfile::tempdir().unwrap();
        let empty =
            resolve_engine_options(&caps, Some(&dir.path().to_string_lossy()), &BTreeMap::new());
        assert!(empty.setoptions.is_empty());
        assert_eq!(empty.eval_fingerprint, None);

        std::fs::write(dir.path().join("KQvK.rtbw"), b"wdl").unwrap();
        let ready =
            resolve_engine_options(&caps, Some(&dir.path().to_string_lossy()), &BTreeMap::new());
        assert_eq!(
            ready.setoptions,
            vec![(
                "SyzygyPath".into(),
                dir.path().to_string_lossy().into_owned()
            )]
        );
        assert!(ready.eval_fingerprint.is_some());
        assert_ne!(ready.eval_fingerprint, rule_off.eval_fingerprint);

        // Adding another tablebase file updates the fingerprint.
        std::fs::write(dir.path().join("KRvK.rtbw"), b"wdl2").unwrap();
        let ready_more =
            resolve_engine_options(&caps, Some(&dir.path().to_string_lossy()), &BTreeMap::new());
        assert_ne!(ready_more.eval_fingerprint, ready.eval_fingerprint);
    }
}
