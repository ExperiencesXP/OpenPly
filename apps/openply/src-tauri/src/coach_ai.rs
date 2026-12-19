//! The optional conversational coach ("Ask Coach"): off by default, opt-in per user, and strictly
//! grounded in OpenPly's own engine and grading facts.
//!
//! * The model is either a local Ollama server or an OpenAI-compatible endpoint the user supplies
//!   (base URL, model and API key). Nothing is contacted while the provider is `off`.
//! * The prompt is built here from verified data only (see [`openply_coach::grounding`]): the
//!   webview sends the question, the chat history and *which* position or archive view it is
//!   about, never the facts themselves.
//! * Every move in the reply is re-checked with `shakmaty` before the UI shows it.
//! * The API key never leaves this process except in the `Authorization` header of a request to
//!   the configured endpoint. It is never logged, never sent to the webview and is scrubbed from
//!   any error text.

use std::time::Duration;

use openply_coach::grounding::{
    ArchiveFacts, ChatMessage, ChatTurn, GroundedBrief, GroundedClaim, GroundedPrinciple,
    GroundingContext, MAX_BRIEFS, MAX_CLAIMS, PositionFacts, ValidatedReply, assemble_messages,
    validate_reply,
};
use openply_insights::InsightsFilter;
use serde::{Deserialize, Serialize};

use crate::commands::Backend;
use crate::error::AppError;
use crate::settings::{CoachAiProvider, DEFAULT_OLLAMA_MODEL, DEFAULT_OLLAMA_URL, Settings};

/// How long one model answer may take (local models on a laptop can be slow).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);
/// Characters of a model reply kept; anything longer is cut.
const MAX_REPLY_CHARS: usize = 8_000;
/// Depth of the engine search when a position has no stored lines.
const CONTEXT_DEPTH: u16 = 14;
/// App-specific environment key, preferred over the conventional OpenAI variable.
const COACH_AI_API_KEY_ENV: &str = "OPENPLY_COACH_AI_API_KEY";
const OPENAI_API_KEY_ENV: &str = "OPENAI_API_KEY";

fn clean_api_key(value: Option<String>) -> Option<String> {
    value
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn environment_api_key_from(openply: Option<String>, openai: Option<String>) -> Option<String> {
    clean_api_key(openply).or_else(|| clean_api_key(openai))
}

fn environment_api_key() -> Option<String> {
    environment_api_key_from(
        std::env::var(COACH_AI_API_KEY_ENV).ok(),
        std::env::var(OPENAI_API_KEY_ENV).ok(),
    )
}

/// Where a chat request goes, resolved from the settings. `Debug` never prints the key.
#[derive(Clone, PartialEq, Eq)]
pub struct CoachAiConfig {
    pub provider: CoachAiProvider,
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for CoachAiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoachAiConfig")
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl CoachAiConfig {
    /// The configured endpoint, or why there is none. `Ok(None)` means the coach is off. A saved
    /// API key takes precedence over `OPENPLY_COACH_AI_API_KEY` and `OPENAI_API_KEY`.
    pub fn from_settings(settings: &Settings) -> Result<Option<CoachAiConfig>, AppError> {
        Self::from_settings_with_env(settings, environment_api_key())
    }

    fn from_settings_with_env(
        settings: &Settings,
        environment_key: Option<String>,
    ) -> Result<Option<CoachAiConfig>, AppError> {
        let trimmed = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        match settings.coach_ai_provider() {
            CoachAiProvider::Off => Ok(None),
            CoachAiProvider::Ollama => {
                let base = trimmed(&settings.coach_ai_ollama_url)
                    .unwrap_or_else(|| DEFAULT_OLLAMA_URL.to_string());
                check_url(&base)?;
                Ok(Some(CoachAiConfig {
                    provider: CoachAiProvider::Ollama,
                    endpoint: join(&base, "api/chat"),
                    model: trimmed(&settings.coach_ai_ollama_model)
                        .unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_string()),
                    api_key: None,
                }))
            }
            CoachAiProvider::Openai => {
                let base = trimmed(&settings.coach_ai_base_url).ok_or_else(|| {
                    AppError::CoachAi(
                        "set the base URL of your OpenAI-compatible endpoint in Settings → Coach AI"
                            .to_string(),
                    )
                })?;
                let url = check_url(&base)?;
                let model = trimmed(&settings.coach_ai_model).ok_or_else(|| {
                    AppError::CoachAi("set a model name in Settings → Coach AI".to_string())
                })?;
                let api_key = clean_api_key(settings.coach_ai_api_key.clone())
                    .or_else(|| clean_api_key(environment_key));
                if api_key.is_some() && url.scheme() == "http" && !is_loopback(&url) {
                    return Err(AppError::CoachAi(
                        "refusing to send the API key over unencrypted http to a remote host; use https"
                            .to_string(),
                    ));
                }
                let endpoint = if base.trim_end_matches('/').ends_with("/chat/completions") {
                    base.trim_end_matches('/').to_string()
                } else {
                    join(&base, "chat/completions")
                };
                Ok(Some(CoachAiConfig {
                    provider: CoachAiProvider::Openai,
                    endpoint,
                    model,
                    api_key,
                }))
            }
        }
    }
}

fn join(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim().trim_end_matches('/'), path)
}

/// An endpoint URL must be plain http(s) and must not embed credentials.
fn check_url(raw: &str) -> Result<reqwest::Url, AppError> {
    let url = reqwest::Url::parse(raw.trim())
        .map_err(|_| AppError::CoachAi("the endpoint URL is not a valid URL".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::CoachAi(
            "the endpoint URL must start with http:// or https://".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::CoachAi(
            "put the API key in its own field, not in the URL".to_string(),
        ));
    }
    if url.host_str().is_none() {
        return Err(AppError::CoachAi(
            "the endpoint URL has no host".to_string(),
        ));
    }
    Ok(url)
}

fn is_loopback(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Fold an incoming settings payload into the stored Coach AI settings: absent fields keep their
/// stored values, an empty key clears it, URLs are validated.
pub fn merge_settings(next: &mut Settings, current: &Settings) -> Result<(), AppError> {
    let clean = |value: Option<String>| {
        value
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    next.coach_ai_provider = next.coach_ai_provider.or(current.coach_ai_provider);
    next.coach_ai_ollama_url = match next.coach_ai_ollama_url.take() {
        Some(url) => clean(Some(url)).or_else(|| Some(DEFAULT_OLLAMA_URL.to_string())),
        None => current.coach_ai_ollama_url.clone(),
    };
    next.coach_ai_ollama_model = match next.coach_ai_ollama_model.take() {
        Some(model) => clean(Some(model)).or_else(|| Some(DEFAULT_OLLAMA_MODEL.to_string())),
        None => current.coach_ai_ollama_model.clone(),
    };
    next.coach_ai_base_url = match next.coach_ai_base_url.take() {
        Some(url) => clean(Some(url)),
        None => current.coach_ai_base_url.clone(),
    };
    next.coach_ai_model = match next.coach_ai_model.take() {
        Some(model) => clean(Some(model)),
        None => current.coach_ai_model.clone(),
    };
    next.coach_ai_api_key = match next.coach_ai_api_key.take() {
        Some(key) => clean(Some(key)),
        None => current.coach_ai_api_key.clone(),
    };
    for url in [&next.coach_ai_ollama_url, &next.coach_ai_base_url]
        .into_iter()
        .flatten()
    {
        check_url(url).map_err(|error| match error {
            AppError::CoachAi(why) => AppError::Settings(why),
            other => other,
        })?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------------------------

fn scrub(text: &str, key: Option<&str>) -> String {
    let mut out: String = text.chars().take(300).collect();
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        out = out.replace(key, "[redacted]");
    }
    out
}

fn client_for(endpoint: &str) -> Result<reqwest::Client, AppError> {
    let mut builder = reqwest::Client::builder().timeout(REQUEST_TIMEOUT);
    // A local model must never be routed through a system proxy.
    if reqwest::Url::parse(endpoint).is_ok_and(|url| is_loopback(&url)) {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|_| AppError::CoachAi("could not start the HTTP client".to_string()))
}

/// Send `messages` to the configured model and return its answer text.
pub async fn complete(
    config: &CoachAiConfig,
    messages: &[ChatMessage],
) -> Result<String, AppError> {
    let client = client_for(&config.endpoint)?;
    let body = match config.provider {
        CoachAiProvider::Ollama => serde_json::json!({
            "model": config.model,
            "messages": messages,
            "stream": false,
            "options": { "temperature": 0 },
        }),
        _ => serde_json::json!({
            "model": config.model,
            "messages": messages,
            "temperature": 0,
            "stream": false,
        }),
    };
    let mut request = client.post(&config.endpoint).json(&body);
    if let Some(key) = config.api_key.as_deref() {
        request = request.bearer_auth(key);
    }
    let key = config.api_key.as_deref();
    let response = request.send().await.map_err(|error| {
        let error = error.without_url();
        let why = if error.is_timeout() {
            "the model did not answer in time".to_string()
        } else if error.is_connect() {
            match config.provider {
                CoachAiProvider::Ollama => {
                    "could not reach Ollama; is it running (`ollama serve`)?".to_string()
                }
                _ => "could not reach the configured endpoint".to_string(),
            }
        } else {
            scrub(&error.to_string(), key)
        };
        AppError::CoachAi(why)
    })?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|_| AppError::CoachAi("the model's answer could not be read".to_string()))?;
    if !status.is_success() {
        return Err(AppError::CoachAi(format!(
            "the endpoint answered {}: {}",
            status.as_u16(),
            scrub(&text, key)
        )));
    }
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| AppError::CoachAi("the model's answer was not JSON".to_string()))?;
    let content = match config.provider {
        CoachAiProvider::Ollama => json.pointer("/message/content"),
        _ => json.pointer("/choices/0/message/content"),
    }
    .and_then(serde_json::Value::as_str)
    .ok_or_else(|| AppError::CoachAi("the model's answer had no message".to_string()))?;
    Ok(content.chars().take(MAX_REPLY_CHARS).collect())
}

// ---------------------------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachChatScope {
    /// One position (Review): FEN, engine lines, the graded move, principles.
    Position,
    /// The archive (Insights): established claims and game briefs.
    Archive,
}

/// What the webview asks. It names the position or view; the facts are gathered here.
#[derive(Debug, Clone, Deserialize)]
pub struct CoachChatRequest {
    pub scope: CoachChatScope,
    #[serde(default)]
    pub game_id: Option<String>,
    /// The ply whose move is discussed (the move played from `fen`), 1-based.
    #[serde(default)]
    pub ply: Option<usize>,
    #[serde(default)]
    pub fen: Option<String>,
    #[serde(default)]
    pub insights_filter: Option<InsightsFilter>,
    #[serde(default)]
    pub history: Vec<ChatTurn>,
    pub question: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoachChatReply {
    pub reply: ValidatedReply,
    /// Exactly what the model was given, so the UI can show its sources.
    pub context: GroundingContext,
    pub provider: CoachAiProvider,
    pub model: String,
}

fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

fn wire_str<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

async fn position_facts(
    backend: &Backend,
    request: &CoachChatRequest,
) -> Result<PositionFacts, AppError> {
    let fen = request
        .fen
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .ok_or_else(|| AppError::Invalid("a position chat needs a FEN".to_string()))?;
    let game_id = request.game_id.as_deref();
    let evals = crate::review_tools::cached_game_evals(backend, game_id);
    let hint = request.ply.and_then(|p| p.checked_sub(1));
    let eval = match crate::review_tools::find_cached_eval(evals.as_ref(), hint, fen) {
        Some(found) => Some(found),
        None => backend.analyse_position(fen, CONTEXT_DEPTH).await.ok(),
    };
    let lines = eval.map(|e| e.lines).unwrap_or_default();
    let mut facts = PositionFacts::from_engine(fen, &lines)
        .map_err(|error| AppError::Invalid(error.to_string()))?;

    let (Some(id), Some(ply)) = (game_id, request.ply.filter(|p| *p >= 1)) else {
        return Ok(facts);
    };
    let Ok(bundle) = backend.get_bundle(id) else {
        return Ok(facts);
    };
    let game = &bundle.game;
    let rating = |r: Option<u16>| r.map(|r| format!(" ({r})")).unwrap_or_default();
    facts.game_label = Some(format!(
        "White: {}{} vs Black: {}{}, result {}",
        game.white.name,
        rating(game.white.rating),
        game.black.name,
        rating(game.black.rating),
        wire_str(&game.result),
    ));
    let matches_ply = bundle
        .positions
        .get(ply - 1)
        .is_some_and(|pos| epd4(&pos.fen_before) == epd4(fen));
    if !matches_ply {
        return Ok(facts);
    }
    if let Some(analysis) = bundle.analysis.plies.get(ply - 1) {
        facts = facts.with_ply(analysis);
        let mover = analysis.color;
        facts.principles = bundle
            .principles
            .side(mover)
            .iter()
            .map(|result| GroundedPrinciple {
                label: result.label.clone(),
                rule: result.rule.clone(),
                status: wire_str(&result.status),
                at_this_move: result
                    .violations
                    .iter()
                    .find(|v| usize::from(v.ply) == ply)
                    .map(|v| format!("{}: {} {}", v.title, v.explanation, v.advice)),
            })
            .collect();
    }
    if let Some(note) = bundle.coach.iter().find(|n| usize::from(n.ply) == ply) {
        let headline = crate::review_tools::spans_text(&note.headline);
        facts.coach_note = Some(format!(
            "{}{}. {}",
            headline,
            note.class.id(),
            crate::review_tools::coach_note_text(note)
        ));
    }
    Ok(facts)
}

fn archive_facts(
    backend: &Backend,
    filter: Option<InsightsFilter>,
) -> Result<ArchiveFacts, AppError> {
    let report = backend.get_insights(filter)?;
    let s = &report.summary;
    let mut summary = vec![format!(
        "{} wins, {} draws, {} losses",
        s.wins, s.draws, s.losses
    )];
    if let Some(acc) = s.mean_accuracy {
        summary.push(format!("mean accuracy {acc:.1}"));
    }
    if let (Some(recent), Some(previous)) = (s.recent_accuracy, s.previous_accuracy) {
        summary.push(format!(
            "accuracy over the latest 20 analysed games {recent:.1}, over the 20 before {previous:.1}"
        ));
    }
    let established: Vec<&openply_insights::model::Claim> = report
        .claims
        .iter()
        .filter(|c| c.status == openply_insights::model::Status::Established)
        .take(MAX_CLAIMS)
        .collect();
    let established_claims = established
        .iter()
        .map(|c| GroundedClaim {
            title: c.title.clone(),
            body: c.body.clone(),
            action: c.action.clone(),
            n: c.n,
            n_unit: c.n_unit.clone(),
            kind: wire_str(&c.kind),
        })
        .collect();
    let principles = report
        .principles
        .iter()
        .filter_map(|p| {
            let rate = p.violation_rate?;
            Some(format!(
                "{}: broken in {:.0}% of {} checked moves",
                p.label,
                rate * 100.0,
                p.observations
            ))
        })
        .collect();
    let mut brief_ids: Vec<&String> = Vec::new();
    for claim in &established {
        for id in &claim.example_ids {
            if brief_ids.len() < MAX_BRIEFS && !brief_ids.contains(&id) {
                brief_ids.push(id);
            }
        }
    }
    let game_briefs = brief_ids
        .into_iter()
        .filter_map(|id| report.games.get(id))
        .map(|brief| {
            let mut label = format!(
                "as {} vs {}{}",
                wire_str(&brief.color),
                brief.opponent,
                brief
                    .opponent_rating
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default()
            );
            if let Some(outcome) = brief.outcome {
                label.push_str(&format!(", {}", wire_str(&outcome)));
            }
            if let Some(opening) = brief.opening.as_deref() {
                label.push_str(&format!(", {opening}"));
            }
            if let Some(acc) = brief.accuracy {
                label.push_str(&format!(", accuracy {acc:.1}"));
            }
            GroundedBrief {
                id: brief.id.clone(),
                label,
            }
        })
        .collect();
    Ok(ArchiveFacts {
        games_considered: report.games_considered,
        games_analysed: report.games_analysed,
        summary,
        established_claims,
        principles,
        game_briefs,
    })
}

/// Answer one question with the configured model, grounded in verified facts only.
pub async fn chat(
    backend: &Backend,
    request: CoachChatRequest,
) -> Result<CoachChatReply, AppError> {
    let config = CoachAiConfig::from_settings(&backend.get_settings())?.ok_or_else(|| {
        AppError::CoachAi("Coach AI is off. Turn it on in Settings → Coach AI.".to_string())
    })?;
    if request.question.trim().is_empty() {
        return Err(AppError::Invalid("ask a question first".to_string()));
    }
    let context = match request.scope {
        CoachChatScope::Position => {
            GroundingContext::Position(Box::new(position_facts(backend, &request).await?))
        }
        CoachChatScope::Archive => {
            GroundingContext::Archive(archive_facts(backend, request.insights_filter.clone())?)
        }
    };
    let messages = assemble_messages(&context, &request.history, &request.question);
    let answer = complete(&config, &messages).await?;
    let facts = match &context {
        GroundingContext::Position(facts) => Some(facts.as_ref()),
        GroundingContext::Archive(_) => None,
    };
    let reply = validate_reply(&answer, facts);
    Ok(CoachChatReply {
        reply,
        context,
        provider: config.provider,
        model: config.model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_coach::grounding::{MoveCheck, ReplySegment};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// A one-shot local HTTP server standing in for the model: it records the raw request and
    /// answers with `status` and `body`. Loopback only; no request leaves the machine.
    async fn mock_endpoint(status: u16, body: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let length = text[..head_end]
                        .lines()
                        .find_map(|l| {
                            let lower = l.to_ascii_lowercase();
                            lower
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if raw.len() >= head_end + 4 + length {
                        break;
                    }
                }
            }
            let reason = if status == 200 { "OK" } else { "Error" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
            String::from_utf8_lossy(&raw).to_string()
        });
        (format!("http://{addr}"), handle)
    }

    fn messages() -> Vec<ChatMessage> {
        vec![
            ChatMessage {
                role: "system".into(),
                content: "FACTS".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "Why?".into(),
            },
        ]
    }

    fn ollama_settings(url: &str) -> Settings {
        Settings {
            coach_ai_provider: Some(CoachAiProvider::Ollama),
            coach_ai_ollama_url: Some(url.to_string()),
            coach_ai_ollama_model: Some("tiny".into()),
            ..Settings::default()
        }
    }

    #[test]
    fn the_coach_is_off_by_default() {
        assert_eq!(
            CoachAiConfig::from_settings(&Settings::default()).unwrap(),
            None
        );
    }

    #[test]
    fn endpoints_are_resolved_and_validated() {
        let ollama = CoachAiConfig::from_settings(&ollama_settings("http://localhost:11434/"))
            .unwrap()
            .unwrap();
        assert_eq!(ollama.endpoint, "http://localhost:11434/api/chat");
        assert_eq!(ollama.model, "tiny");

        let openai = Settings {
            coach_ai_provider: Some(CoachAiProvider::Openai),
            coach_ai_base_url: Some("https://llm.example/v1".into()),
            coach_ai_model: Some("m".into()),
            coach_ai_api_key: Some("sk-secret".into()),
            ..Settings::default()
        };
        let config = CoachAiConfig::from_settings(&openai).unwrap().unwrap();
        assert_eq!(config.endpoint, "https://llm.example/v1/chat/completions");
        assert!(!format!("{config:?}").contains("sk-secret"));

        let plain_remote = Settings {
            coach_ai_base_url: Some("http://llm.example/v1".into()),
            ..openai.clone()
        };
        let refused = CoachAiConfig::from_settings(&plain_remote).unwrap_err();
        assert!(refused.to_string().contains("unencrypted"), "{refused}");

        let missing_model = Settings {
            coach_ai_model: None,
            ..openai
        };
        assert!(CoachAiConfig::from_settings(&missing_model).is_err());
    }

    #[test]
    fn environment_api_keys_are_trimmed_and_saved_keys_take_precedence() {
        assert_eq!(
            environment_api_key_from(Some(" sk-app ".into()), Some("sk-openai".into())).as_deref(),
            Some("sk-app")
        );
        assert_eq!(
            environment_api_key_from(None, Some(" sk-openai ".into())).as_deref(),
            Some("sk-openai")
        );
        assert_eq!(environment_api_key_from(Some("  ".into()), None), None);

        let settings = Settings {
            coach_ai_provider: Some(CoachAiProvider::Openai),
            coach_ai_base_url: Some("https://llm.example/v1".into()),
            coach_ai_model: Some("m".into()),
            ..Settings::default()
        };
        let config = CoachAiConfig::from_settings_with_env(&settings, Some(" sk-env ".into()))
            .unwrap()
            .unwrap();
        assert_eq!(config.api_key.as_deref(), Some("sk-env"));

        let saved = Settings {
            coach_ai_api_key: Some("sk-saved".into()),
            ..settings
        };
        let config = CoachAiConfig::from_settings_with_env(&saved, Some("sk-env".into()))
            .unwrap()
            .unwrap();
        assert_eq!(config.api_key.as_deref(), Some("sk-saved"));
    }

    #[test]
    fn settings_merge_keeps_secrets_and_rejects_credentials_in_urls() {
        let current = Settings {
            coach_ai_provider: Some(CoachAiProvider::Openai),
            coach_ai_base_url: Some("https://llm.example/v1".into()),
            coach_ai_api_key: Some("sk-keep".into()),
            ..Settings::default()
        };
        let mut next = Settings {
            coach_ai_provider: None,
            coach_ai_api_key: None,
            coach_ai_base_url: None,
            ..Settings::default()
        };
        merge_settings(&mut next, &current).unwrap();
        assert_eq!(next.coach_ai_provider, Some(CoachAiProvider::Openai));
        assert_eq!(next.coach_ai_api_key.as_deref(), Some("sk-keep"));
        assert_eq!(
            next.coach_ai_base_url.as_deref(),
            Some("https://llm.example/v1")
        );

        let mut cleared = Settings {
            coach_ai_api_key: Some("  ".into()),
            ..Settings::default()
        };
        merge_settings(&mut cleared, &current).unwrap();
        assert_eq!(cleared.coach_ai_api_key, None);

        let mut bad = Settings {
            coach_ai_base_url: Some("https://user:pw@llm.example/v1".into()),
            ..Settings::default()
        };
        assert!(matches!(
            merge_settings(&mut bad, &current),
            Err(AppError::Settings(_))
        ));
        let mut ftp = Settings {
            coach_ai_ollama_url: Some("ftp://localhost".into()),
            ..Settings::default()
        };
        assert!(merge_settings(&mut ftp, &current).is_err());
    }

    #[tokio::test]
    async fn ollama_requests_carry_the_grounded_messages() {
        let (url, server) = mock_endpoint(
            200,
            r#"{"message":{"role":"assistant","content":"Play [[e4]]."}}"#.to_string(),
        )
        .await;
        let config = CoachAiConfig::from_settings(&ollama_settings(&url))
            .unwrap()
            .unwrap();
        let answer = complete(&config, &messages()).await.unwrap();
        assert_eq!(answer, "Play [[e4]].");
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /api/chat HTTP/1.1"), "{raw}");
        assert!(raw.contains("\"model\":\"tiny\""), "{raw}");
        assert!(raw.contains("\"stream\":false"), "{raw}");
        assert!(raw.contains("FACTS"), "{raw}");
        assert!(!raw.to_ascii_lowercase().contains("authorization"), "{raw}");
    }

    #[tokio::test]
    async fn openai_requests_send_the_key_only_in_the_header_and_errors_scrub_it() {
        let (url, server) = mock_endpoint(
            200,
            r#"{"choices":[{"message":{"role":"assistant","content":"Nf3 develops."}}]}"#
                .to_string(),
        )
        .await;
        let config = CoachAiConfig {
            provider: CoachAiProvider::Openai,
            endpoint: format!("{url}/v1/chat/completions"),
            model: "m".into(),
            api_key: Some("sk-test-key".into()),
        };
        assert_eq!(
            complete(&config, &messages()).await.unwrap(),
            "Nf3 develops."
        );
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /v1/chat/completions"), "{raw}");
        assert!(raw.contains("authorization: Bearer sk-test-key"), "{raw}");
        let body = &raw[raw.find("\r\n\r\n").unwrap()..];
        assert!(
            !body.contains("sk-test-key"),
            "the key is never in the body"
        );

        let (url, _server) =
            mock_endpoint(401, r#"{"error":"bad key sk-test-key"}"#.to_string()).await;
        let failing = CoachAiConfig {
            endpoint: format!("{url}/v1/chat/completions"),
            ..config
        };
        let error = complete(&failing, &messages())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("401"), "{error}");
        assert!(!error.contains("sk-test-key"), "{error}");
    }

    #[tokio::test]
    async fn an_unreachable_model_is_a_clear_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let config = CoachAiConfig::from_settings(&ollama_settings(&format!("http://{addr}")))
            .unwrap()
            .unwrap();
        let error = complete(&config, &messages())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("Ollama"), "{error}");
    }

    #[tokio::test]
    async fn chat_is_refused_while_the_coach_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let backend = crate::commands::tests::test_backend(dir.path());
        let error = chat(
            &backend,
            CoachChatRequest {
                scope: CoachChatScope::Position,
                game_id: None,
                ply: None,
                fen: Some(openply_core::START_FEN.into()),
                insights_filter: None,
                history: Vec::new(),
                question: "Why e4?".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("Coach AI is off"), "{error}");
    }

    #[tokio::test]
    async fn a_position_chat_grounds_the_prompt_and_flags_illegal_moves() {
        let dir = tempfile::tempdir().unwrap();
        let backend = crate::commands::tests::test_backend(dir.path());
        let (url, server) = mock_endpoint(
            200,
            r#"{"message":{"content":"[[e4]] is best; [[Qxf7#]] is not possible."}}"#.to_string(),
        )
        .await;
        backend.set_settings(ollama_settings(&url), None).unwrap();
        let reply = chat(
            &backend,
            CoachChatRequest {
                scope: CoachChatScope::Position,
                game_id: None,
                ply: None,
                fen: Some(openply_core::START_FEN.into()),
                insights_filter: None,
                history: Vec::new(),
                question: "What should White play?".into(),
            },
        )
        .await
        .unwrap();
        let raw = server.await.unwrap();
        assert!(raw.contains("Answer ONLY from the FACTS"), "{raw}");
        assert!(raw.contains("legal_moves_san"), "{raw}");
        assert!(raw.contains("What should White play?"), "{raw}");
        let GroundingContext::Position(facts) = &reply.context else {
            panic!("position context expected");
        };
        assert_eq!(facts.legal_moves_san.len(), 20);
        assert_eq!(reply.reply.illegal_moves, ["Qxf7#"]);
        let first = reply
            .reply
            .segments
            .iter()
            .find_map(|s| match s {
                ReplySegment::Move { check, san, .. } => Some((*check, san.clone())),
                ReplySegment::Text { .. } => None,
            })
            .unwrap();
        assert_eq!(first, (MoveCheck::Legal, Some("e4".to_string())));
    }
}
