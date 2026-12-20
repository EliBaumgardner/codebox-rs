# Choosing a turn profile

A turn profile changes request construction or enforcement. [The parser](../../crates/codebox-rig-adapter/src/config.rs) accepts a specific flat set of keys. Unknown keys and unknown situation names are errors. Inspect the effective policy after applying overrides.

| Intent | Checked-in example | Important condition |
|---|---|---|
| Start in code mode | [coding.toml](../../eval-train/turn_profiles/coding.toml) | Task mode and write permission are separate fields. |
| Check header linkage | [link.toml](../../eval-train/luna/link.toml) | The explicit guard list replaces defaults. |
| Request one cutoff recovery | [recovery.toml](../../eval-train/turn_profiles/recovery.toml) | Requires the conditions described in [recovery](recovery.md). |
| Check generated boundary cases | [verification.toml](../../eval-train/turn_profiles/verification.toml) | Adds a separately charged derivation call when eligible. |
| Require a local C++ edit | [required-edit.toml](../../eval-train/turn_profiles/required-edit.toml) | Requires the local coder route and eligible current source files. |
| Retain eligible reads across a restart | [restart-reads.toml](../../eval-train/turn_profiles/restart-reads.toml) | Revalidate file bytes first. |

For a situation rule, a line such as `when.edit_unchecked = "Run the public check on the saved file."` changes a follow-up request. It does not itself execute the check.

[Configuration tests](../../crates/codebox-rig-adapter/tests/turn_profile.rs), [Operations](README.md)
