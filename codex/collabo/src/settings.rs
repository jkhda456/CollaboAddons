//! The settings the app turned the add-on on with, as codex configuration.
//!
//! collaboCore's engine writes them to `/etc/collabo/addons/codex.json`, less an `apiKey` for an
//! https `baseUrl`: that became a secret the host adds to requests, and the guest never sees it.
//! Here they become codex configuration merged into its packaged defaults, the lowest layer, so
//! `/etc/codex/config.toml`, `~/.codex/config.toml`, a project's `.codex/config.toml`, profiles
//! and `-c` all override them. What any guest needs comes first ([`GUEST_DEFAULTS`]).
//!
//! | Setting | Codex configuration |
//! |---|---|
//! | `provider` | `openai` (the default: the OpenAI API, or a gateway that speaks it at `baseUrl`); `compatible`: an OpenAI-compatible server (the Responses API) at `baseUrl`, a local LLM (vLLM, llama.cpp, Ollama, LM Studio) or a hosted one; `ollama`, `lmstudio`: codex's own local providers |
//! | `baseUrl` | `openai_base_url`, or the provider's `base_url` |
//! | `apiKey` | present only for a plain-http `baseUrl`: the key codex sends |
//! | `auth` | `apiKey` (the default for `openai`: the app's key, on the host) or `chatgpt` (sign in with a ChatGPT account, by a one-time code) |
//! | `home` | codex's home (`CODEX_HOME`), e.g. a mounted folder, so that a sign-in and the sessions outlive the sandbox |
//! | `providerName` | the provider's name, for `compatible` |
//! | `model`, `reasoningEffort`, `reasoningSummary`, `verbosity`, `approvalPolicy`, `sandboxMode`, `contextWindow`, `autoCompactTokenLimit`, `webSearch`, `instructions` | `model`, `model_reasoning_effort`, `model_reasoning_summary`, `model_verbosity`, `approval_policy`, `sandbox_mode`, `model_context_window`, `model_auto_compact_token_limit`, `web_search`, `developer_instructions` |
//! | `config` | an object of codex configuration, merged last |
//! | anything else | codex configuration of that name (`mcp_servers`, `features`, `profiles`, …) |

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Map;
use serde_json::Value;

/// Where the engine writes the settings.
pub const SETTINGS_FILE: &str = "/etc/collabo/addons/codex.json";
/// Another settings file (the add-on's tests); also makes [`crate::in_guest`] true.
pub const SETTINGS_ENV: &str = "COLLABO_CODEX_SETTINGS";
/// The API key codex sends when the app's key stays on the host, which replaces it.
pub const HOST_KEY_PLACEHOLDER: &str = "collabo-host-key";
/// The provider `compatible` (and `ollama` / `lmstudio` at another address) is configured as.
pub const PROVIDER_ID: &str = "collabo";

/// What codex in any guest is configured with, under the app's settings.
pub const GUEST_DEFAULTS: &str = r#"
# collaboCore: the machine is the sandbox. Its WebAssembly kernel has none of codex's own
# sandboxes (seccomp, Landlock, bubblewrap), so commands run as they are, inside it.
sandbox_mode = "danger-full-access"
# No updates from inside a sandbox, and no desktop editor to open files in.
check_for_update_on_startup = false
file_opener = "none"
"#;

/// Settings codex's configuration knows under another name.
const RENAMED: [(&str, &str); 10] = [
    ("model", "model"),
    ("reasoningEffort", "model_reasoning_effort"),
    ("reasoningSummary", "model_reasoning_summary"),
    ("verbosity", "model_verbosity"),
    ("approvalPolicy", "approval_policy"),
    ("sandboxMode", "sandbox_mode"),
    ("contextWindow", "model_context_window"),
    ("autoCompactTokenLimit", "model_auto_compact_token_limit"),
    ("webSearch", "web_search"),
    ("instructions", "developer_instructions"),
];
/// Settings that are not configuration of their own.
const OWN: [&str; 7] = ["provider", "baseUrl", "apiKey", "providerName", "auth", "home", "config"];

fn settings_path() -> PathBuf {
    std::env::var_os(SETTINGS_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SETTINGS_FILE))
}

/// The app's settings: empty when there are none (the add-on was turned on with `true`).
pub fn load() -> &'static Map<String, Value> {
    static SETTINGS: OnceLock<Map<String, Value>> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        let path = settings_path();
        match std::fs::read(&path) {
            Err(_) => Map::new(),
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(Value::Object(settings)) => settings,
                _ => {
                    tracing::warn!(path = %path.display(), "the add-on's settings are not a JSON object; ignoring them");
                    Map::new()
                }
            },
        }
    })
}

/// codex's packaged defaults (`embedded`) with, in a guest, [`GUEST_DEFAULTS`] and the app's
/// settings merged in.
pub fn packaged_defaults(embedded: &str) -> Cow<'_, str> {
    if !crate::in_guest() {
        return Cow::Borrowed(embedded);
    }
    merged_defaults(embedded, load()).map_or(Cow::Borrowed(embedded), Cow::Owned)
}

fn merged_defaults(embedded: &str, settings: &Map<String, Value>) -> Option<String> {
    let mut table: toml::Table = embedded.parse().ok()?;
    merge(&mut table, GUEST_DEFAULTS.parse().ok()?);
    merge(&mut table, configuration(settings));
    toml::to_string(&table).ok()
}

/// The API key codex uses, in a guest, when it has no credentials of its own and talks to the
/// OpenAI provider: the app's key when the engine left it in the settings (a plain-http
/// `baseUrl`, to which the host adds no secrets), else [`HOST_KEY_PLACEHOLDER`], which the host
/// replaces with the app's key on the way out.
pub fn fallback_api_key() -> Option<String> {
    if !crate::in_guest() {
        return None;
    }
    fallback_api_key_for(load())
}

fn fallback_api_key_for(settings: &Map<String, Value>) -> Option<String> {
    if provider(settings) != "openai" {
        return None; // the other providers carry their key in their configuration
    }
    if settings.get("auth").and_then(Value::as_str) == Some("chatgpt") {
        return None; // codex asks to sign in
    }
    Some(
        settings
            .get("apiKey")
            .and_then(Value::as_str)
            .unwrap_or(HOST_KEY_PLACEHOLDER)
            .to_string(),
    )
}

/// codex's home from the app's `home` setting, in a guest, made when missing (`CODEX_HOME`
/// overrides it).
pub fn codex_home() -> Option<String> {
    if !crate::in_guest() {
        return None;
    }
    let home = load().get("home").and_then(Value::as_str)?.trim();
    if home.is_empty() {
        return None;
    }
    if let Err(error) = std::fs::create_dir_all(home) {
        tracing::warn!(home, %error, "cannot make the add-on's codex home");
    }
    Some(home.to_string())
}

fn provider(settings: &Map<String, Value>) -> &str {
    settings
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("openai")
}

/// The settings as codex configuration.
pub fn configuration(settings: &Map<String, Value>) -> toml::Table {
    let mut config = toml::Table::new();
    for (key, value) in settings {
        let own = OWN.contains(&key.as_str()) || RENAMED.iter().any(|(from, _)| from == key);
        if !own && let Some(value) = to_toml(value) {
            config.insert(key.clone(), value);
        }
    }
    for (from, to) in RENAMED {
        if let Some(value) = settings.get(from).and_then(to_toml) {
            config.insert(to.to_string(), value);
        }
    }

    let base_url = settings
        .get("baseUrl")
        .and_then(Value::as_str)
        .map(|url| url.trim().trim_end_matches('/'))
        .filter(|url| !url.is_empty());
    let provider = provider(settings);
    match (provider, base_url) {
        ("openai", base_url) => {
            config.insert("model_provider".into(), "openai".into());
            if let Some(base_url) = base_url {
                config.insert("openai_base_url".into(), base_url.into());
            }
        }
        ("ollama" | "lmstudio", None) => {
            config.insert("model_provider".into(), provider.into());
            config.insert("oss_provider".into(), provider.into());
        }
        (provider, base_url) => {
            let (name, default_url) = match provider {
                "ollama" => ("Ollama", "http://localhost:11434/v1"),
                "lmstudio" => ("LM Studio", "http://localhost:1234/v1"),
                _ => ("OpenAI-compatible", "http://localhost:8000/v1"),
            };
            let name = settings
                .get("providerName")
                .and_then(Value::as_str)
                .unwrap_or(name);
            let mut entry = toml::Table::new();
            entry.insert("name".into(), name.into());
            entry.insert("base_url".into(), base_url.unwrap_or(default_url).into());
            entry.insert("wire_api".into(), "responses".into());
            if let Some(key) = settings.get("apiKey").and_then(Value::as_str) {
                entry.insert("experimental_bearer_token".into(), key.into());
            }
            let mut providers = toml::Table::new();
            providers.insert(PROVIDER_ID.into(), entry.into());
            merge(&mut config, toml::Table::from_iter([("model_providers".to_string(), providers.into())]));
            config.insert("model_provider".into(), PROVIDER_ID.into());
        }
    }

    if let Some(Some(toml::Value::Table(extra))) = settings.get("config").map(to_toml) {
        merge(&mut config, extra);
    }
    config
}

/// JSON as TOML: TOML has no null, so a null leaves the setting out.
fn to_toml(value: &Value) -> Option<toml::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(value) => toml::Value::Boolean(*value),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => toml::Value::Integer(integer),
            None => toml::Value::Float(number.as_f64()?),
        },
        Value::String(text) => toml::Value::String(text.clone()),
        Value::Array(items) => toml::Value::Array(items.iter().filter_map(to_toml).collect()),
        Value::Object(fields) => toml::Value::Table(
            fields
                .iter()
                .filter_map(|(key, value)| Some((key.clone(), to_toml(value)?)))
                .collect(),
        ),
    })
}

/// `over` into `base`: tables merge key by key, anything else replaces.
fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base)), toml::Value::Table(over)) => merge(base, over),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
