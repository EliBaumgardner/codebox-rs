use codebox_rig_adapter::scrub_json;

#[test]
fn token_counts_and_allocation_survive_scrubbing() {
    let raw = serde_json::json!({
        "token_allocation": {"system_base_est_tokens": 12, "provider_prompt_tokens": 179},
        "context_tokens": 288,
        "total_tokens": 400,
    });
    let clean = scrub_json(&raw);
    assert_eq!(clean["token_allocation"]["system_base_est_tokens"], 12);
    assert_eq!(clean["token_allocation"]["provider_prompt_tokens"], 179);
    assert_eq!(clean["context_tokens"], 288);
    assert_eq!(clean["total_tokens"], 400);
}

#[test]
fn token_secrets_stay_redacted() {
    let raw = serde_json::json!({
        "access_token": "abc123",
        "token": "xyz789",
        "refresh_token": "r456",
        "api_key": "sk-1",
    });
    let clean = scrub_json(&raw);
    for key in ["access_token", "token", "refresh_token", "api_key"] {
        assert_eq!(clean[key], "[REDACTED]", "{key} must stay redacted");
    }
}
