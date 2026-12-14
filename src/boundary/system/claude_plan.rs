//! Rilevamento del piano Claude dalle credenziali locali di Claude Code.
//!
//! Si leggono SOLO `claudeAiOauth.subscriptionType` e `claudeAiOauth.rateLimitTier` da
//! `.credentials.json`: i campi dei token non vengono mai deserializzati e né il contenuto del file
//! né gli errori di parsing finiscono in log o messaggi.

use serde::Deserialize;
use std::io::Read;

/// Oltre questa dimensione il file non è quello atteso: si ignora.
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
struct Creds {
    #[serde(rename = "claudeAiOauth")]
    oauth: Option<Oauth>,
}

#[derive(Deserialize)]
struct Oauth {
    #[serde(rename = "subscriptionType")]
    subscription_type: Option<String>,
    #[serde(rename = "rateLimitTier")]
    rate_limit_tier: Option<String>,
}

#[derive(Deserialize)]
struct Settings {
    #[serde(rename = "apiKeyHelper")]
    api_key_helper: Option<serde_json::Value>,
}

/// Abbonamento + tier -> id di `usage::CLAUDE_PLANS`.
pub fn map_plan(sub: &str, tier: &str) -> Option<&'static str> {
    match sub.trim().to_ascii_lowercase().as_str() {
        "pro" => Some("pro"),
        "max" => Some(if tier.to_ascii_lowercase().contains("20x") { "max20" } else { "max5" }),
        "team" => Some("team"),
        "enterprise" => Some("enterprise"),
        _ => None,
    }
}

/// Piano da un testo `.credentials.json` (puro, per i test).
fn plan_from_credentials(text: &str) -> Option<&'static str> {
    let creds: Creds = serde_json::from_str(text).ok()?;
    let o = creds.oauth?;
    map_plan(o.subscription_type.as_deref()?, o.rate_limit_tier.as_deref().unwrap_or(""))
}

fn has_api_key_helper(text: &str) -> bool {
    serde_json::from_str::<Settings>(text).ok().is_some_and(|s| s.api_key_helper.is_some_and(|v| !v.is_null()))
}

fn read_capped(path: &std::path::Path) -> Option<String> {
    let mut s = String::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES + 1).read_to_string(&mut s).ok()?;
    (s.len() as u64 <= MAX_BYTES).then_some(s)
}

/// Piano Claude rilevato (abbonamento dalle credenziali, altrimenti API se c'è una chiave).
pub fn detect() -> Option<&'static str> {
    let home = super::usage::claude_home();
    if let Some(h) = &home
        && let Some(p) = read_capped(&h.join(".credentials.json")).and_then(|t| plan_from_credentials(&t))
    {
        return Some(p);
    }
    let helper = home.and_then(|h| read_capped(&h.join("settings.json"))).is_some_and(|t| has_api_key_helper(&t));
    (helper || std::env::var_os("ANTHROPIC_API_KEY").is_some()).then_some("api")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_table() {
        assert_eq!(map_plan("pro", ""), Some("pro"));
        assert_eq!(map_plan("max", "default_claude_max_20x"), Some("max20"));
        assert_eq!(map_plan("max", "default_claude_max_5x"), Some("max5"));
        assert_eq!(map_plan("max", ""), Some("max5"));
        assert_eq!(map_plan("team", "x"), Some("team"));
        assert_eq!(map_plan("Enterprise", ""), Some("enterprise"));
        assert_eq!(map_plan("free", ""), None);
        assert_eq!(map_plan("", ""), None);
    }

    #[test]
    fn parses_fixture_without_touching_tokens() {
        let j = r#"{"claudeAiOauth":{"accessToken":"FAKE-TOKEN","refreshToken":"FAKE-R","expiresAt":1,
            "scopes":["a"],"subscriptionType":"max","rateLimitTier":"default_claude_max_20x"}}"#;
        assert_eq!(plan_from_credentials(j), Some("max20"));
    }

    #[test]
    fn malformed_or_missing_is_none() {
        assert_eq!(plan_from_credentials("{not json"), None);
        assert_eq!(plan_from_credentials("{}"), None);
        assert_eq!(plan_from_credentials(r#"{"claudeAiOauth":{}}"#), None);
        assert_eq!(plan_from_credentials(""), None);
    }

    #[test]
    fn api_key_helper_detection() {
        assert!(has_api_key_helper(r#"{"apiKeyHelper":"echo k"}"#));
        assert!(!has_api_key_helper(r#"{"theme":"dark"}"#));
        assert!(!has_api_key_helper("garbage"));
    }
}
