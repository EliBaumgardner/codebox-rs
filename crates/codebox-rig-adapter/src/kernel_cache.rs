//! One prompt-cache request for a session's turn calls, in Rig's provider-neutral options, so every API route
//! reuses the prefix its provider has cached instead of each provider being handled here.
//!
//! Every provider the harness reaches through an API keeps a prefix cache, and each starts it differently:
//! Anthropic caches only up to a `cache_control` marker; OpenAI caches without one but routes a request to a
//! cache by `prompt_cache_key`; Gemini and `llama-server` cache on their own. Rig names the intent once and
//! each provider maps it: [`GenerationOptions::cache`] `Short` is the marker on Anthropic and nothing on
//! Gemini, `llama-server` or OpenAI from GPT-5.6; an agent's [`CacheKey`] is `prompt_cache_key` on OpenAI and
//! nothing elsewhere.
//!
//! Rig already asks for `Short` when the model's catalog entry lists it, and keys each agent's calls by the
//! agent's id. Two gaps remain, measured on rig-core 0.47.2: a model whose entry has no retention data
//! (Claude Haiku 5.5, any model the harness lists itself) is sent no marker, and the key changes with every
//! app, so the prompts of one interactive session reach different caches. This asks for `Short` wherever the
//! catalog does not rule it out and keys every agent of the session by the session. A command line or the
//! desktop bridge keeps its own cache and takes no options, so it is left out.

use rig_core::completion::{CacheRetention, GenerationOptions};
use rig_ecs::prelude::*;

/// What every turn call of the run asks of its provider's prompt cache.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionCache {
    /// The retention to ask for, or `None` when the model's catalog entry lists retentions without the short
    /// one: Rig refuses a retention the entry does not list, and the provider then caches by its default.
    pub retention: Option<CacheRetention>,
    /// The key each agent's calls are sent under, unless the agent has one (a fork keeps its source's).
    pub key: Option<String>,
}

impl SessionCache {
    /// The cache request for the model `choice` names, for the session `session_id`.
    ///
    /// The retention is the short one wherever the catalog does not rule it out: an entry that lists no
    /// retentions is one Rig refuses none for, and the short retention is the provider's default price, where
    /// a long one costs more to write on Anthropic.
    pub(crate) fn for_model(models: &Models, choice: &str, session_id: Option<&str>) -> Self {
        let retention = match models.0.catalog().resolve(choice) {
            Ok(found) => {
                let listed = &found.spec.caching.retention;
                (listed.is_empty() || listed.contains(&CacheRetention::Short))
                    .then_some(CacheRetention::Short)
            }
            Err(_) => Some(CacheRetention::Short),
        };
        Self {
            retention,
            key: session_id.map(session_key),
        }
    }

    /// Asks `options` for this retention, keeping one another part of the harness already set.
    pub(crate) fn apply(&self, options: &mut GenerationOptions) {
        if options.cache.is_none() {
            options.cache = self.retention;
        }
    }

    /// Adds the cache request to `app`: the retention on each turn call, the session's key on each agent.
    pub(crate) fn add_to(self, app: &mut App) {
        if let Some(key) = self.key.clone() {
            app.add_observer(
                move |added: On<Add<Agent>>,
                      keyed: Query<(), With<CacheKey>>,
                      mut commands: Commands| {
                    if !keyed.contains(added.entity) {
                        commands.entity(added.entity).insert(CacheKey(key.clone()));
                    }
                },
            );
        }
        app.insert_resource(self).add_systems(
            AgentPass,
            share_session_cache.in_set(PrepareSystems::Fit),
        );
    }
}

/// The key a session's calls are cached under: a digest of the session id, so the id itself is not sent.
pub(crate) fn session_key(session_id: &str) -> String {
    let digest = rig_core::tool::content_hash(session_id.as_bytes()).0;
    format!("codebox-{}", &digest[..32])
}

/// Each turn call as it is admitted asks for the run's retention.
fn share_session_cache(
    cache: Res<SessionCache>,
    mut calls: Query<&mut ModelRequest, (Added<Admitted>, With<TurnCall>)>,
) {
    for mut call in &mut calls {
        cache.apply(&mut call.request_mut().options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig_core::catalog::{Connector, ModelSpec};
    use rig_core::providers::registry::ProviderId;

    fn models_with(vendor: &str, model: &str, retention: Vec<CacheRetention>) -> Models {
        let mut connector = Connector::default();
        let vendor = ProviderId::catalog(vendor).expect("a vendor Rig lists");
        let mut spec = ModelSpec::new(vendor, model);
        spec.caching.retention = retention;
        connector.catalog_mut().insert(spec);
        Models(connector)
    }

    #[test]
    fn short_retention_unless_the_catalog_lists_retentions_without_it() {
        let cases = [
            (vec![], Some(CacheRetention::Short)),
            (
                vec![CacheRetention::None, CacheRetention::Short, CacheRetention::Long],
                Some(CacheRetention::Short),
            ),
            (vec![CacheRetention::Long], None),
        ];
        for (listed, expected) in cases {
            let models = models_with("openai", "listed-model", listed.clone());
            let cache = SessionCache::for_model(&models, "openai/listed-model", Some("s"));
            assert_eq!(cache.retention, expected, "{listed:?}");
        }
        let unlisted = SessionCache::for_model(&Models::default(), "openai/unlisted", None);
        assert_eq!(unlisted.retention, Some(CacheRetention::Short));
        assert_eq!(unlisted.key, None);
    }

    #[test]
    fn a_session_keeps_one_key_and_sessions_do_not_share_one() {
        assert_eq!(session_key("a"), session_key("a"));
        assert_ne!(session_key("a"), session_key("b"));
        assert!(!session_key("session-with-a-name").contains("name"));
        assert_eq!(session_key("a").len(), "codebox-".len() + 32);
    }

    #[test]
    fn options_another_part_set_are_kept() {
        let cache = SessionCache {
            retention: Some(CacheRetention::Short),
            key: Some("k".into()),
        };
        let mut options = GenerationOptions::default();
        options.cache = Some(CacheRetention::None);
        cache.apply(&mut options);
        assert_eq!(options.cache, Some(CacheRetention::None));
    }
}
