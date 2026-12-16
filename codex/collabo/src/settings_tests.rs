use super::*;
use pretty_assertions::assert_eq;
use serde_json::json;

fn settings(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => unreachable!("an object"),
    }
}

fn config(value: Value) -> toml::Table {
    configuration(&settings(value))
}

#[test]
fn no_settings_is_the_openai_provider() {
    let expected: toml::Table = r#"model_provider = "openai""#.parse().unwrap();
    assert_eq!(config(json!({})), expected);
}

#[test]
fn openai_at_another_base_url() {
    let expected: toml::Table = r#"
        model_provider = "openai"
        openai_base_url = "https://gateway.example/v1"
        model = "gpt-5.5"
    "#
    .parse()
    .unwrap();
    assert_eq!(
        config(json!({"baseUrl": "https://gateway.example/v1/", "model": "gpt-5.5"})),
        expected
    );
}

#[test]
fn a_compatible_server_is_a_provider_of_its_own() {
    let expected: toml::Table = r#"
        model = "qwen3-coder"
        model_provider = "collabo"
        model_reasoning_effort = "high"
        [model_providers.collabo]
        name = "OpenAI-compatible"
        base_url = "http://192.168.64.1:8000/v1"
        wire_api = "responses"
        experimental_bearer_token = "dummy"
    "#
    .parse()
    .unwrap();
    assert_eq!(
        config(json!({
            "provider": "compatible",
            "baseUrl": "http://192.168.64.1:8000/v1",
            "apiKey": "dummy",
            "model": "qwen3-coder",
            "reasoningEffort": "high",
        })),
        expected
    );
}

#[test]
fn ollama_is_codex_own_provider_unless_elsewhere() {
    let expected: toml::Table = r#"
        model_provider = "ollama"
        oss_provider = "ollama"
    "#
    .parse()
    .unwrap();
    assert_eq!(config(json!({"provider": "ollama"})), expected);

    let elsewhere = config(json!({"provider": "ollama", "baseUrl": "http://10.0.0.2:11434/v1"}));
    assert_eq!(elsewhere["model_provider"].as_str(), Some(PROVIDER_ID));
    assert_eq!(
        elsewhere["model_providers"][PROVIDER_ID]["name"].as_str(),
        Some("Ollama")
    );
}

#[test]
fn other_keys_pass_through_and_config_merges_last() {
    let got = config(json!({
        "approvalPolicy": "never",
        "mcp_servers": {"docs": {"command": "python3", "args": ["-m", "docs"]}},
        "nothing": null,
        "auth": "chatgpt",
        "home": "/work/.codex",
        "config": {"approval_policy": "untrusted", "features": {"web_search_request": true}},
    }));
    let expected: toml::Table = r#"
        model_provider = "openai"
        approval_policy = "untrusted"
        [mcp_servers.docs]
        command = "python3"
        args = ["-m", "docs"]
        [features]
        web_search_request = true
    "#
    .parse()
    .unwrap();
    assert_eq!(got, expected);
}

#[test]
fn defaults_merge_under_the_settings() {
    let embedded = "cli_auth_credentials_store = \"file\"\nfile_opener = \"vscode\"\n[history]\npersistence = \"save-all\"\n";
    let merged: toml::Table = merged_defaults(embedded, &settings(json!({"sandboxMode": "read-only"})))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(merged["cli_auth_credentials_store"].as_str(), Some("file"));
    assert_eq!(merged["file_opener"].as_str(), Some("none"));
    assert_eq!(merged["sandbox_mode"].as_str(), Some("read-only"));
    assert_eq!(merged["history"]["persistence"].as_str(), Some("save-all"));
    assert_eq!(merged["check_for_update_on_startup"].as_bool(), Some(false));
}

#[test]
fn the_fallback_key() {
    assert_eq!(
        fallback_api_key_for(&settings(json!({}))).as_deref(),
        Some(HOST_KEY_PLACEHOLDER)
    );
    assert_eq!(
        fallback_api_key_for(&settings(json!({"baseUrl": "http://10.0.0.2:8080/v1", "apiKey": "k"})))
            .as_deref(),
        Some("k")
    );
    assert_eq!(fallback_api_key_for(&settings(json!({"provider": "compatible"}))), None);
    assert_eq!(fallback_api_key_for(&settings(json!({"auth": "chatgpt"}))), None);
}
