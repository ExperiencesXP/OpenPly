//! The sealed-live opt-in (docs/review-spec.md section 8).
//!
//! During-game analysis is a core OpenPly feature that is **off by default**, because chess.com's
//! Fair Play Policy forbids it. Turning it on is the user's decision and needs one explicit
//! acknowledgement: [`gate`] refuses the transition from off to on unless the call carries
//! `acknowledged_warning: true`, and [`SEALED_LIVE_WARNING`] is the text shown next to the toggle.
//!
//! The policy sentences below are quoted verbatim (including chess.com's own straight quotes
//! around "blunder checking", which are part of the sentence we quote).

use serde::Serialize;

/// Shown when the toggle is switched on and in its settings description (spec section 8.2).
pub const SEALED_LIVE_WARNING: &str = "\
Turning this on lets OpenPly analyse games while they are still being played. Nothing from a \
running game is ever shown: no evaluation, no best move, no arrow, no class, no sound, no \
figure that moves with the position. The review opens, already analysed, once the game has ended.

chess.com's Fair Play Policy says, verbatim:

\"Do not use chess engines, software of any kind, bots, plugins, browser extensions, or any tools \
that analyze positions during play.\"

\"Do not perform any automated analysis or \"blunder checking\" of your games in progress.\"

Games against chess.com's bots are explicitly exempt from that rule.

Enabling this is your own decision, not OpenPly's. You are responsible for how you use it, and a \
platform may close an account it finds breaking its own policy. OpenPly keeps the setting off \
until you confirm this warning.";

/// The payload of `get_sealed_live_warning`, so the UI never hard-codes the policy text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SealedLiveWarning {
    pub warning: String,
    pub enabled: bool,
    pub acknowledgement_required: bool,
    /// Archive key the toggle writes (`link.sealed_live`).
    pub key: String,
}

impl SealedLiveWarning {
    pub fn new(enabled: bool) -> SealedLiveWarning {
        SealedLiveWarning {
            warning: SEALED_LIVE_WARNING.to_string(),
            enabled,
            acknowledgement_required: true,
            key: crate::settings::KEY_SEALED_LIVE.to_string(),
        }
    }
}

/// Why a settings save was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateError {
    /// The call tried to turn sealed live on without `acknowledged_warning: true`.
    AcknowledgementMissing,
}

impl GateError {
    pub fn message(self) -> &'static str {
        match self {
            GateError::AcknowledgementMissing => {
                "sealed live analysis can only be enabled with acknowledged_warning: true"
            }
        }
    }
}

/// Decide whether `requested` may replace `stored`.
///
/// * off -> off, or anything -> off: always allowed (turning it off needs no acknowledgement).
/// * off -> on: needs the acknowledgement.
/// * on -> on: no acknowledgement needed; the user already gave it, and a plain settings save
///   (theme, labels, engine path) must not be blocked by this toggle.
pub fn gate(stored: bool, requested: bool, acknowledged: bool) -> Result<(), GateError> {
    if requested && !stored && !acknowledged {
        return Err(GateError::AcknowledgementMissing);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_quotes_both_policy_sentences_verbatim() {
        assert!(SEALED_LIVE_WARNING.contains(
            "\"Do not use chess engines, software of any kind, bots, plugins, browser extensions, \
             or any tools that analyze positions during play.\""
        ));
        assert!(SEALED_LIVE_WARNING.contains(
            "\"Do not perform any automated analysis or \"blunder checking\" of your games in \
             progress.\""
        ));
    }

    #[test]
    fn the_warning_says_who_decides_and_who_is_exempt() {
        let text = SEALED_LIVE_WARNING.to_lowercase();
        assert!(text.contains("bots are explicitly exempt"));
        assert!(text.contains("your own decision"));
        assert!(text.contains("nothing from a running game is ever shown"));
        assert!(text.contains("off until you confirm"));
    }

    #[test]
    fn the_warning_never_claims_an_engine_is_allowed() {
        // Regression guard: the text must not read as permission from chess.com.
        assert!(!SEALED_LIVE_WARNING.contains("chess.com allows"));
        assert!(SEALED_LIVE_WARNING.contains("a platform may close an account"));
    }

    #[test]
    fn turning_it_on_needs_the_acknowledgement() {
        assert_eq!(
            gate(false, true, false),
            Err(GateError::AcknowledgementMissing)
        );
        assert!(gate(false, true, true).is_ok());
    }

    #[test]
    fn turning_it_off_and_keeping_it_on_need_no_acknowledgement() {
        assert!(gate(true, false, false).is_ok());
        assert!(gate(false, false, false).is_ok());
        assert!(gate(true, true, false).is_ok());
    }

    #[test]
    fn the_payload_carries_the_key_and_the_flag() {
        let payload = SealedLiveWarning::new(true);
        assert!(payload.enabled);
        assert!(payload.acknowledgement_required);
        assert_eq!(payload.key, "link.sealed_live");
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["key"], "link.sealed_live");
        assert_eq!(json["enabled"], true);
        assert_eq!(json["warning"], SEALED_LIVE_WARNING);
    }

    #[test]
    fn the_gate_error_explains_itself() {
        assert!(
            GateError::AcknowledgementMissing
                .message()
                .contains("acknowledged_warning")
        );
    }
}
