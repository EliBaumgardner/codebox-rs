use codebox_rig_adapter::{ProviderUsageQuery, fetch_provider_usage};
use std::fs;

fn bridge_query(prompts_completed: usize) -> ProviderUsageQuery {
    ProviderUsageQuery {
        provider: "bridge".to_string(),
        model: String::new(),
        has_custom_base_url: false,
        prompts_completed,
        session_prompt_tokens: 0,
        session_completion_tokens: 0,
        session_cache_read_tokens: 0,
    }
}

#[tokio::test]
async fn bridge_usage_is_read_once_per_turn_even_when_the_read_fails() {
    let scratch = std::env::temp_dir().join(format!("codebox-bridge-usage-{}", std::process::id()));
    fs::create_dir_all(&scratch).unwrap();
    let reads = scratch.join("usage-reads.log");
    let _ = fs::remove_file(&reads);
    let nudger = scratch.join("bridge-nudge.sh");
    fs::write(
        &nudger,
        format!("echo read >> '{}'\nexit 1\n", reads.display()),
    )
    .unwrap();
    // SAFETY: this test binary holds this one test, so nothing else reads the variable.
    unsafe { std::env::set_var("CODEBOX_BRIDGE_NUDGE_CMD", &nudger) };
    let read_count = || {
        fs::read_to_string(&reads)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    };

    let first = fetch_provider_usage(&bridge_query(0)).await.unwrap();
    let again = fetch_provider_usage(&bridge_query(0)).await.unwrap();
    assert_eq!(first.summary, "0 turns");
    assert_eq!(again.summary, "0 turns");
    assert_eq!(
        read_count(),
        1,
        "a failed read is not retried until a turn completes"
    );

    fetch_provider_usage(&bridge_query(1)).await.unwrap();
    assert_eq!(read_count(), 2, "a completed turn reads the usage again");
}
