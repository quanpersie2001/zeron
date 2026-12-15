use super::*;
use serde_json::json;

fn patch(value: serde_json::Value) -> ModelsPatch {
    serde_json::from_value(value).unwrap()
}

fn file_json(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(root.join(FILE_NAME)).unwrap()).unwrap()
}

fn write_raw(root: &Path, value: serde_json::Value) {
    std::fs::write(root.join(FILE_NAME), serde_json::to_vec(&value).unwrap()).unwrap();
}

fn codes(result: Result<(), Vec<FieldError>>) -> Vec<(&'static str, Option<String>, &'static str)> {
    result
        .unwrap_err()
        .into_iter()
        .map(|error| (error.field, error.id, error.code))
        .collect()
}

fn row(id: &str) -> Model {
    Model {
        id: id.into(),
        label: id.to_uppercase(),
        description: None,
        provider: None,
        reasoning_levels: vec![zeron_proto::ReasoningLevel::High],
        options: vec![],
        default: false,
    }
}

fn ids(models: &[Model]) -> Vec<&str> {
    models.iter().map(|model| model.id.as_str()).collect()
}

#[test]
fn settings_round_trip_through_an_owner_only_versioned_file() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    store
        .set(
            HarnessId::Codex,
            &patch(json!({
                "default": "gpt-a",
                "custom": {"put": [{"id": " gw/preview[1m] ", "label": " Preview "}, {"id": "plain"}]},
                "order": ["plain", "gpt-a"],
                "hidden": {"add": ["gpt-old"]},
                "favorite": [{"id": "gpt-a", "favorite": true}]
            })),
        )
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({"version": 1, "agents": {"codex": {
            "default": "gpt-a",
            "custom": [{"id": "gw/preview[1m]", "label": "Preview"}, {"id": "plain"}],
            "order": ["plain", "gpt-a"],
            "hidden": ["gpt-old"],
            "favorites": ["gpt-a"]
        }}})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(tmp.path().join(FILE_NAME)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let reopened = AgentModels::open(tmp.path());
    let view = serde_json::to_value(reopened.view(HarnessId::Codex)).unwrap();
    assert_eq!(
        view,
        json!({
            "customSupported": true,
            "default": "gpt-a",
            "custom": [
                {"id": "gw/preview[1m]", "label": "Preview", "efforts": [], "options": []},
                {"id": "plain", "efforts": [], "options": []}
            ],
            "order": ["plain", "gpt-a"],
            "hidden": ["gpt-old"],
            "favorites": ["gpt-a"],
            "customEfforts": [
                {"id": "low", "label": "Low"},
                {"id": "medium", "label": "Medium"},
                {"id": "high", "label": "High"},
                {"id": "xhigh", "label": "Extra high"},
                {"id": "max", "label": "Max"}
            ],
            "customOptions": [
                {"id": "serviceTier", "label": "Service Tier", "optionId": "serviceTier"}
            ]
        })
    );
    assert_eq!(
        serde_json::to_value(reopened.view(HarnessId::Pi)).unwrap(),
        json!({"customSupported": false, "default": null, "custom": [], "order": [], "hidden": [], "favorites": []})
    );
}

#[test]
fn fields_patch_independently_and_an_empty_agent_leaves_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::ClaudeCode;
    store
        .set(id, &patch(json!({"default": "opus", "order": ["a", "b"], "hidden": {"add": ["x", "y"]}})))
        .unwrap();
    store
        .set(id, &patch(json!({"hidden": {"add": ["z", "x"], "remove": ["y"]}})))
        .unwrap();
    let stored = store.get(id);
    assert_eq!(stored.default.as_deref(), Some("opus"));
    assert_eq!(stored.order, ["a", "b"]);
    assert_eq!(stored.hidden, ["x", "z"]);
    store.set(id, &patch(json!({"order": ["b"]}))).unwrap();
    assert_eq!(store.get(id).order, ["b"]);
    assert_eq!(store.get(id).default.as_deref(), Some("opus"));
    store.set(id, &patch(json!({"default": ""}))).unwrap();
    assert_eq!(store.get(id).default, None);
    store.set(id, &patch(json!({"default": "opus"}))).unwrap();
    store
        .set(id, &patch(json!({"default": null, "order": [], "hidden": {"remove": ["x", "z"]}})))
        .unwrap();
    assert_eq!(file_json(tmp.path()), json!({"version": 1, "agents": {}}));
}

#[test]
fn usage_fallback_round_trips_at_file_scope_and_survives_agent_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    store
        .set(HarnessId::Codex, &patch(json!({"default": "gpt-a"})))
        .unwrap();
    store
        .set_usage_fallback(Some(UsageFallback::new("pi".into(), "openai/gpt".into())))
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({
            "version": 1,
            "agents": {"codex": {"default": "gpt-a"}},
            "usageFallback": {"harness": "pi", "model": "openai/gpt"}
        })
    );
    assert_eq!(
        serde_json::to_value(store.usage_fallback_view()).unwrap(),
        json!({"usageFallback": {"harness": "pi", "model": "openai/gpt"}})
    );
    store
        .set(HarnessId::Codex, &patch(json!({"order": ["gpt-a"]})))
        .unwrap();
    assert_eq!(file_json(tmp.path())["usageFallback"]["model"], json!("openai/gpt"));
    let reopened = AgentModels::open(tmp.path());
    assert_eq!(
        reopened.usage_fallback(),
        Some(UsageFallback::new("pi".into(), "openai/gpt".into()))
    );
    reopened.set_usage_fallback(None).unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({"version": 1, "agents": {"codex": {"default": "gpt-a", "order": ["gpt-a"]}}})
    );
}

#[test]
fn usage_fallback_validation_and_malformed_legacy_values_are_conservative() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    assert_eq!(
        codes(store.set_usage_fallback(Some(UsageFallback::new("bad/agent".into(), "x".into())))),
        vec![("fallback", Some("bad/agent".into()), "slash")]
    );
    assert_eq!(
        codes(store.set_usage_fallback(Some(UsageFallback::new("pi".into(), "".into())))),
        vec![("fallback", Some("".into()), "empty")]
    );
    assert!(!tmp.path().join(FILE_NAME).exists());

    write_raw(
        tmp.path(),
        json!({
            "version": 1,
            "agents": {},
            "usageFallback": {"harness": "", "model": "x"},
            "future": {"kept": true}
        }),
    );
    let store = AgentModels::open(tmp.path());
    assert_eq!(store.usage_fallback(), None);
    store
        .set(HarnessId::Codex, &patch(json!({"default": "gpt-a"})))
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({
            "version": 1,
            "agents": {"codex": {"default": "gpt-a"}},
            "usageFallback": {"harness": "", "model": "x"},
            "future": {"kept": true}
        })
    );
}

#[test]
fn files_from_before_favorites_decode_with_none_starred() {
    let tmp = tempfile::tempdir().unwrap();
    write_raw(
        tmp.path(),
        json!({"version": 1, "agents": {"codex": {"default": "gpt-a", "hidden": ["gpt-old"]}}}),
    );
    let store = AgentModels::open(tmp.path());
    let stored = store.get(HarnessId::Codex);
    assert_eq!(stored.default.as_deref(), Some("gpt-a"));
    assert_eq!(stored.hidden, ["gpt-old"]);
    assert!(stored.favorites.is_empty());
    assert_eq!(
        serde_json::to_value(store.view(HarnessId::Codex)).unwrap(),
        json!({
            "customSupported": true,
            "default": "gpt-a",
            "custom": [],
            "order": [],
            "hidden": ["gpt-old"],
            "favorites": [],
            "customEfforts": [
                {"id": "low", "label": "Low"},
                {"id": "medium", "label": "Medium"},
                {"id": "high", "label": "High"},
                {"id": "xhigh", "label": "Extra high"},
                {"id": "max", "label": "Max"}
            ],
            "customOptions": [
                {"id": "serviceTier", "label": "Service Tier", "optionId": "serviceTier"}
            ]
        })
    );
}

#[test]
fn unknown_keys_at_every_level_survive_a_save() {
    let tmp = tempfile::tempdir().unwrap();
    write_raw(
        tmp.path(),
        json!({
            "version": 1,
            "future": {"a": 1},
            "agents": {
                "codex": {"futureList": ["f"], "custom": [{"id": "c1", "futureChoice": ["x"]}]},
                "registry:someone.agent": {"default": "m", "later": true}
            }
        }),
    );
    let store = AgentModels::open(tmp.path());
    store
        .set(HarnessId::Codex, &patch(json!({"custom": {"put": [{"id": "c2"}]}})))
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({
            "version": 1,
            "future": {"a": 1},
            "agents": {
                "codex": {"futureList": ["f"], "custom": [{"id": "c1", "futureChoice": ["x"]}, {"id": "c2"}]},
                "registry:someone.agent": {"default": "m", "later": true}
            }
        })
    );
}

#[test]
fn a_newer_file_is_kept_and_blocks_saving() {
    let tmp = tempfile::tempdir().unwrap();
    let newer = json!({"version": 2, "agents": {"codex": {"default": "m"}}});
    write_raw(tmp.path(), newer.clone());
    let store = AgentModels::open(tmp.path());
    assert_eq!(store.view(HarnessId::Codex).file, Some(FileState::Newer));
    assert_eq!(store.get(HarnessId::Codex), StoredModels::default());
    assert_eq!(
        codes(store.set(HarnessId::Codex, &patch(json!({"default": "x"})))),
        [("file", None, "newer_file")]
    );
    assert_eq!(file_json(tmp.path()), newer);
}

#[test]
fn a_file_that_is_not_json_is_moved_aside_and_the_store_starts_empty() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(FILE_NAME), b"{not json").unwrap();
    let store = AgentModels::open(tmp.path());
    let bad = tmp.path().join(format!("{FILE_NAME}.bad"));
    assert_eq!(std::fs::read(&bad).unwrap(), b"{not json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&bad).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(!tmp.path().join(FILE_NAME).exists());
    assert_eq!(store.view(HarnessId::Codex).file, Some(FileState::Reset));
    store.set(HarnessId::Codex, &patch(json!({"default": "m"}))).unwrap();
    assert_eq!(store.view(HarnessId::Codex).file, None);
    assert_eq!(store.view(HarnessId::Pi).file, Some(FileState::Reset));
    std::fs::write(tmp.path().join(FILE_NAME), b"[]").unwrap();
    AgentModels::open(tmp.path());
    assert!(tmp.path().join(format!("{FILE_NAME}.bad.1")).exists());
}

#[test]
fn one_bad_agent_entry_is_left_out_and_the_original_survives_a_write() {
    let tmp = tempfile::tempdir().unwrap();
    let original = json!({
        "version": 1,
        "agents": {"codex": {"order": "not a list"}, "pi": {"default": "p"}}
    });
    write_raw(tmp.path(), original.clone());
    let store = AgentModels::open(tmp.path());
    assert_eq!(store.get(HarnessId::Pi).default.as_deref(), Some("p"));
    assert_eq!(store.view(HarnessId::Codex).file, Some(FileState::Reset));
    assert_eq!(store.view(HarnessId::Pi).file, None);
    store.set(HarnessId::Pi, &patch(json!({"order": ["p"]}))).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(
        &std::fs::read(tmp.path().join(format!("{FILE_NAME}.bad"))).unwrap(),
    )
    .unwrap();
    assert_eq!(kept, original);
    store.set(HarnessId::Pi, &patch(json!({"order": []}))).unwrap();
    assert!(!tmp.path().join(format!("{FILE_NAME}.bad.1")).exists());
    assert_eq!(
        file_json(tmp.path()),
        json!({"version": 1, "agents": {"pi": {"default": "p"}}})
    );
}

#[test]
fn ids_are_checked_and_a_refused_patch_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::ClaudeCode;
    store.set(id, &patch(json!({"default": "keep"}))).unwrap();
    let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
    let long = "m".repeat(MAX_ID + 1);
    let refused = [
        (json!({"custom": {"put": [{"id": "a\tb"}]}}), ("custom", Some("a\tb"), "control")),
        (json!({"custom": {"put": [{"id": "  "}]}}), ("custom", Some(""), "empty")),
        (json!({"custom": {"put": [{"id": long}]}}), ("custom", Some(long.as_str()), "too_long")),
        (json!({"custom": {"put": [{"id": "--model"}]}}), ("custom", Some("--model"), "dash")),
        (
            json!({"custom": {"put": [{"id": "x", "label": "a\nb"}]}}),
            ("custom", Some("x"), "label_control"),
        ),
        (
            json!({"custom": {"put": [{"id": "x", "label": "l".repeat(MAX_LABEL + 1)}]}}),
            ("custom", Some("x"), "label_too_long"),
        ),
        (
            json!({"custom": {"put": [{"id": "x"}, {"id": " x "}]}}),
            ("custom", Some("x"), "duplicate"),
        ),
        (json!({"order": ["a", "b", "a"]}), ("order", Some("a"), "duplicate")),
        (json!({"order": ["a\u{7f}"]}), ("order", Some("a\u{7f}"), "control")),
        (json!({"hidden": {"add": [""]}}), ("hidden", Some(""), "empty")),
        (json!({"default": "a\u{1b}[31m"}), ("default", Some("a\u{1b}[31m"), "control")),
        (json!({"hidden": {"add": ["keep"]}}), ("default", Some("keep"), "hidden")),
    ];
    for (value, (field, bad, code)) in refused {
        assert_eq!(
            codes(store.set(id, &patch(value.clone()))),
            [(field, bad.map(str::to_string), code)],
            "{value}"
        );
    }
    let many: Vec<_> = (0..=MAX_CUSTOM).map(|n| json!({"id": format!("m{n}")})).collect();
    assert_eq!(
        codes(store.set(id, &patch(json!({"custom": {"put": many}})))),
        [("custom", None, "too_many")]
    );
    let many: Vec<_> = (0..=MAX_IDS).map(|n| format!("m{n}")).collect();
    assert_eq!(
        codes(store.set(id, &patch(json!({"order": many})))),
        [("order", None, "too_many")]
    );
    assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
    assert_eq!(store.get(id).default.as_deref(), Some("keep"));
}

#[test]
fn custom_models_are_only_for_claude_code_and_codex() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    for id in [HarnessId::Pi, HarnessId::Cursor, HarnessId::Antigravity, HarnessId::Devin] {
        assert_eq!(
            codes(store.set(id, &patch(json!({"custom": {"put": [{"id": "m"}]}})))),
            [("custom", None, "unsupported")]
        );
        store.set(id, &patch(json!({"default": "m", "order": ["m"]}))).unwrap();
    }
    for id in [HarnessId::ClaudeCode, HarnessId::Codex] {
        store.set(id, &patch(json!({"custom": {"put": [{"id": "m"}]}}))).unwrap();
    }
}

#[test]
fn removing_a_custom_model_drops_it_from_order_hidden_favorites_and_default() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::Codex;
    store
        .set(
            id,
            &patch(json!({
                "custom": {"put": [{"id": "c1"}, {"id": "c2"}]},
                "order": ["c1", "c2", "gpt"],
                "hidden": {"add": ["c2", "old"]},
                "favorite": [{"id": "c2", "favorite": true}, {"id": "live", "favorite": true}],
                "default": "c1"
            })),
        )
        .unwrap();
    store
        .set(id, &patch(json!({"custom": {"remove": ["c1", " c2 ", "gpt"]}})))
        .unwrap();
    let stored = store.get(id);
    assert!(stored.custom.is_empty());
    assert_eq!(stored.order, ["gpt"]);
    assert_eq!(stored.hidden, ["old"]);
    assert_eq!(stored.favorites, ["live"]);
    assert_eq!(stored.default, None);
}

#[test]
fn custom_models_follow_the_catalog_and_order_sorts_the_list() {
    let stored: StoredModels = serde_json::from_value(json!({
        "custom": [
            {"id": "gw/new", "label": "Gateway new"},
            {"id": "live-b", "label": "Shadowed"},
            {"id": "-bad"},
            {"id": "bad\u{0}id"},
            {"id": "nolabel"}
        ],
        "order": ["nolabel", "live-c", "unknown"]
    }))
    .unwrap();
    let catalog = vec![row("live-a"), row("live-b"), row("live-c")];
    let merged = apply(HarnessId::Codex, catalog.clone(), &stored);
    assert_eq!(ids(&merged), ["nolabel", "live-c", "live-a", "live-b", "gw/new"]);
    assert_eq!(merged[0].label, "nolabel");
    assert_eq!(merged[0].reasoning_levels, [zeron_proto::ReasoningLevel::High]);
    assert!(!merged[0].default);
    assert_eq!(merged[3].label, "LIVE-B");
    assert_eq!(merged[4].label, "Gateway new");
    assert_eq!(listed_custom(HarnessId::Codex, &stored, &merged), ["gw/new", "live-b", "nolabel"]);

    let pi = apply(HarnessId::Pi, catalog.clone(), &stored);
    assert_eq!(ids(&pi), ["live-c", "live-a", "live-b"]);
    assert!(listed_custom(HarnessId::Pi, &stored, &pi).is_empty());

    let unordered = StoredModels {
        order: vec![],
        ..stored.clone()
    };
    assert_eq!(
        ids(&apply(HarnessId::ClaudeCode, catalog, &unordered)),
        ["live-a", "live-b", "live-c", "gw/new", "nolabel"]
    );
}

#[test]
fn hosted_hiding_happens_before_custom_models_join() {
    let hosted = crate::hosted_models::validate(
        &serde_json::to_vec(&json!({
            "schema": 1,
            "harnesses": {"codex": {"models": [
                {"id": "gw-new", "hidden": true},
                {"id": "live-a", "hidden": true}
            ]}}
        }))
        .unwrap(),
    )
    .unwrap()
    .harnesses
    .remove("codex")
    .unwrap();
    let overlaid = crate::hosted_models::apply(
        vec![row("live-a"), row("live-b")],
        &hosted,
        None,
        crate::hosted_models::Source::Cli,
    );
    assert_eq!(ids(&overlaid), ["live-b"]);
    let stored: StoredModels =
        serde_json::from_value(json!({"custom": [{"id": "gw-new"}, {"id": "live-a"}]})).unwrap();
    assert_eq!(
        ids(&apply(HarnessId::Codex, overlaid, &stored)),
        ["live-b", "gw-new", "live-a"]
    );
}

#[test]
fn the_default_is_reported_only_when_the_catalog_lists_it() {
    let stored = StoredModels {
        default: Some("live-b".into()),
        ..Default::default()
    };
    assert_eq!(
        listed_default(&stored, &[row("live-a"), row("live-b")]).as_deref(),
        Some("live-b")
    );
    assert_eq!(listed_default(&stored, &[row("live-a")]), None);
}

#[test]
fn hidden_is_reported_only_for_listed_models_that_are_not_custom() {
    let stored: StoredModels = serde_json::from_value(json!({
        "custom": [{"id": "mine"}],
        "hidden": ["live-a", "gone", "mine"]
    }))
    .unwrap();
    let merged = apply(HarnessId::Codex, vec![row("live-a"), row("live-b")], &stored);
    assert_eq!(listed_hidden(HarnessId::Codex, &stored, &merged), ["live-a"]);
}

#[test]
fn favorites_patch_independently_and_keep_their_order() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::Codex;
    store
        .set(id, &patch(json!({"default": "gpt-a", "hidden": {"add": ["gpt-old"]}})))
        .unwrap();
    store
        .set(
            id,
            &patch(json!({"favorite": [
                {"id": "gpt-a", "favorite": true},
                {"id": "gpt-b", "favorite": true},
                {"id": "gpt-a", "favorite": true}
            ]})),
        )
        .unwrap();
    assert_eq!(store.get(id).favorites, ["gpt-a", "gpt-b"]);
    assert_eq!(store.get(id).default.as_deref(), Some("gpt-a"));
    assert_eq!(store.get(id).hidden, ["gpt-old"]);
    store
        .set(
            id,
            &patch(json!({"favorite": [
                {"id": "missing", "favorite": false},
                {"id": "gpt-a", "favorite": false}
            ]})),
        )
        .unwrap();
    assert_eq!(store.get(id).favorites, ["gpt-b"]);
    assert_eq!(store.get(id).hidden, ["gpt-old"]);
    store
        .set(
            id,
            &patch(json!({"default": null, "hidden": {"remove": ["gpt-old"]}, "favorite": [{"id": "gpt-b", "favorite": false}]})),
        )
        .unwrap();
    assert_eq!(file_json(tmp.path()), json!({"version": 1, "agents": {}}));
}

#[test]
fn favorite_ids_are_checked_and_capped() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::Codex;
    store.set(id, &patch(json!({"favorite": [{"id": "keep", "favorite": true}]}))).unwrap();
    let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
    assert_eq!(
        codes(store.set(id, &patch(json!({"favorite": [{"id": "", "favorite": true}]})))),
        [("favorite", Some("".to_string()), "empty")]
    );
    let many: Vec<_> = (0..=MAX_IDS).map(|n| json!({"id": format!("m{n}"), "favorite": true})).collect();
    assert_eq!(
        codes(store.set(id, &patch(json!({"favorite": many})))),
        [("favorite", None, "too_many")]
    );
    assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
    assert_eq!(store.get(id).favorites, ["keep"]);
}

#[test]
fn favorites_are_reported_only_for_listed_models_including_custom_models() {
    let stored: StoredModels = serde_json::from_value(json!({
        "custom": [{"id": "mine"}],
        "favorites": ["live-a", "gone", "mine"]
    }))
    .unwrap();
    let merged = apply(HarnessId::Codex, vec![row("live-a"), row("live-b")], &stored);
    assert_eq!(listed_favorites(&stored, &merged), ["live-a", "mine"]);
}

#[test]
fn custom_efforts_and_options_are_validated_canonicalized_and_preserved() {
    let tmp = tempfile::tempdir().unwrap();
    let store = AgentModels::open(tmp.path());
    let id = HarnessId::ClaudeCode;
    store
        .set(id, &patch(json!({"custom": {"put": [{"id": "c", "label": "Old"}]}})))
        .unwrap();
    let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
    for (value, code) in [
        (json!({"custom": {"put": [{"id": "c", "efforts": ["turbo"]}]}}), "unknown_effort"),
        (json!({"custom": {"put": [{"id": "c", "efforts": ["low", "low"]}]}}), "duplicate_effort"),
        (json!({"custom": {"put": [{"id": "c", "options": ["unknown"]}]}}), "unknown_option"),
        (json!({"custom": {"put": [{"id": "c", "options": ["serviceTier"]}]}}), "unsupported_option"),
        (
            json!({"custom": {"put": [{"id": "c", "options": ["contextWindow", "contextWindow1m"]}]}}),
            "duplicate_option",
        ),
    ] {
        assert_eq!(
            codes(store.set(id, &patch(value.clone()))),
            [("custom", Some("c".to_string()), code)],
            "{value}"
        );
    }
    let many_efforts: Vec<_> = (0..=model_presets::MAX_EFFORTS).map(|_| "low").collect();
    assert_eq!(
        codes(store.set(
            id,
            &patch(json!({"custom": {"put": [{"id": "c", "efforts": many_efforts}]}})),
        )),
        [("custom", Some("c".to_string()), "too_many_efforts")]
    );
    let many_options: Vec<_> = (0..=model_presets::MAX_OPTIONS).map(|_| "fastMode").collect();
    assert_eq!(
        codes(store.set(
            id,
            &patch(json!({"custom": {"put": [{"id": "c", "options": many_options}]}})),
        )),
        [("custom", Some("c".to_string()), "too_many_options")]
    );
    assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);

    store
        .set(
            id,
            &patch(json!({"custom": {"put": [{
                "id": "c",
                "label": "Named",
                "efforts": ["high", "low", "max"],
                "options": ["contextWindow1m", "thinking"]
            }]}})),
        )
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({"version": 1, "agents": {"claude-code": {"custom": [{
            "id": "c",
            "label": "Named",
            "efforts": ["low", "high", "max"],
            "options": ["thinking", "contextWindow1m"]
        }]}}})
    );
    let view = serde_json::to_value(store.view(id)).unwrap();
    assert_eq!(
        view["customOptions"],
        json!([
            {"id": "fastMode", "label": "Fast Mode", "optionId": "fastMode"},
            {"id": "thinking", "label": "Thinking", "optionId": "thinking"},
            {"id": "contextWindow", "label": "200K Context Window", "optionId": "contextWindow"},
            {"id": "contextWindow1m", "label": "1M Context Window", "optionId": "contextWindow"}
        ])
    );
    let pi_view = serde_json::to_value(store.view(HarnessId::Pi)).unwrap();
    assert!(pi_view.get("customEfforts").is_none());
    assert!(pi_view.get("customOptions").is_none());

    store
        .set(id, &patch(json!({"custom": {"put": [{"id": "c", "label": "Renamed"}]}})))
        .unwrap();
    let stored = store.get(id);
    assert_eq!(stored.custom[0].label.as_deref(), Some("Renamed"));
    assert_eq!(stored.custom[0].efforts, ["low", "high", "max"]);
    assert_eq!(stored.custom[0].options, ["thinking", "contextWindow1m"]);

    store
        .set(id, &patch(json!({"custom": {"put": [{"id": "c", "efforts": [], "options": []}]}})))
        .unwrap();
    assert_eq!(
        file_json(tmp.path()),
        json!({"version": 1, "agents": {"claude-code": {"custom": [{"id": "c"}]}}})
    );
}

#[test]
fn custom_presets_shape_catalog_rows_and_empty_presets_copy_the_first_model() {
    let mut first = row("live-a");
    first.options = vec![model_presets::option("fastMode").unwrap()];
    let stored: StoredModels = serde_json::from_value(json!({
        "custom": [
            {"id": "fallback", "label": "Fallback"},
            {
                "id": "picked",
                "label": "Picked",
                "efforts": ["max", "low"],
                "options": ["contextWindow1m", "thinking"]
            }
        ]
    }))
    .unwrap();
    let merged = apply(HarnessId::ClaudeCode, vec![first.clone()], &stored);
    let fallback = merged.iter().find(|model| model.id == "fallback").unwrap();
    assert_eq!(fallback.reasoning_levels, first.reasoning_levels);
    assert_eq!(fallback.options, first.options);
    let picked = merged.iter().find(|model| model.id == "picked").unwrap();
    assert_eq!(
        picked.reasoning_levels,
        [zeron_proto::ReasoningLevel::Low, zeron_proto::ReasoningLevel::Max]
    );
    assert_eq!(
        picked.options.iter().map(|option| option.id.as_str()).collect::<Vec<_>>(),
        ["thinking", "contextWindow"]
    );
    let window = picked.options.iter().find(|option| option.id == "contextWindow").unwrap();
    assert_eq!(window.default_choice, "1m");
    assert_eq!(
        window
            .choices
            .iter()
            .map(|choice| choice.id.as_str())
            .collect::<Vec<_>>(),
        ["200k", "1m"]
    );

    let stored: StoredModels = serde_json::from_value(json!({
        "custom": [{"id": "codex-custom", "efforts": ["xhigh"], "options": ["serviceTier"]}]
    }))
    .unwrap();
    let merged = apply(HarnessId::Codex, vec![row("gpt-live")], &stored);
    let picked = merged.iter().find(|model| model.id == "codex-custom").unwrap();
    assert_eq!(picked.reasoning_levels, [zeron_proto::ReasoningLevel::XHigh]);
    assert_eq!(picked.options.len(), 1);
    assert_eq!(picked.options[0].id, "serviceTier");
    assert_eq!(picked.options[0].default_choice, "default");
}

#[test]
fn shared_stores_are_one_per_folder() {
    let one = tempfile::tempdir().unwrap();
    let two = tempfile::tempdir().unwrap();
    let first = AgentModels::shared(one.path());
    first.set(HarnessId::Codex, &patch(json!({"default": "m"}))).unwrap();
    assert_eq!(AgentModels::shared(one.path()).get(HarnessId::Codex).default.as_deref(), Some("m"));
    assert_eq!(AgentModels::shared(two.path()).get(HarnessId::Codex).default, None);
}
