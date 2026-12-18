//! Where a tree's live decisions are sent and whose credential they use: the endpoint and model a key is
//! routed to, and the precedence of TreeJev's settings files and the environment. No network.

use std::fs;

use codebox_runtime::trees::LiveJev;

#[test]
fn typesafe_keys_go_to_typesafe_and_openrouter_keys_to_openrouters_systemone() {
    let typesafe = LiveJev {
        api_key: "ts-123".into(),
        endpoint: "https://api.typesafe.ai/v1/".into(),
    };
    assert_eq!(
        typesafe.target(),
        (
            "https://api.typesafe.ai/v1/systemone".to_string(),
            "jev-latest".to_string()
        )
    );
    assert_eq!(typesafe.provider(), "TypeSafe");
    let by_key = LiveJev {
        api_key: "sk-or-abc".into(),
        endpoint: "https://api.typesafe.ai/v1".into(),
    };
    assert_eq!(
        by_key.target(),
        (
            "https://openrouter.ai/api/v1/systemone".to_string(),
            "~typesafe/jev-latest".to_string()
        )
    );
    assert_eq!(by_key.provider(), "OpenRouter");
    let by_endpoint = LiveJev {
        api_key: "k".into(),
        endpoint: "https://openrouter.ai/api/v1".into(),
    };
    assert_eq!(
        by_endpoint.target().0,
        "https://openrouter.ai/api/v1/systemone"
    );
}

#[test]
fn config_precedence_is_local_file_then_global_file_then_environment() {
    let base = std::env::temp_dir().join(format!("codebox-tree-live-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let project = base.join("project");
    let global = base.join("global");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&global).unwrap();
    assert_eq!(
        LiveJev::from_config(&project, &global)
            .filter(|_| std::env::var("TYPESAFE_API_KEY").is_err()
                && std::env::var("TREEJEV_API_KEY").is_err()),
        None
    );
    fs::write(
        global.join("config.json"),
        r#"{"apiKey":"g-key","apiEndpoint":"https://g.example/v1"}"#,
    )
    .unwrap();
    assert_eq!(
        LiveJev::from_config(&project, &global),
        Some(LiveJev {
            api_key: "g-key".into(),
            endpoint: "https://g.example/v1".into()
        })
    );
    fs::write(project.join(".treejev.json"), r#"{"apiKey":"l-key"}"#).unwrap();
    assert_eq!(
        LiveJev::from_config(&project, &global),
        Some(LiveJev {
            api_key: "l-key".into(),
            endpoint: "https://g.example/v1".into()
        })
    );
    fs::write(
        project.join(".treejev.json"),
        r#"{"evaluationMode":"mock"}"#,
    )
    .unwrap();
    assert_eq!(LiveJev::from_config(&project, &global), None);
    fs::write(project.join(".treejev.json"), "not json").unwrap();
    assert_eq!(
        LiveJev::from_config(&project, &global),
        Some(LiveJev {
            api_key: "g-key".into(),
            endpoint: "https://g.example/v1".into()
        })
    );
}
