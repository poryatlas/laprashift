use super::*;
use crate::ai::tests::{custom, task};
use serde_json::json;
use std::fs;
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("LapraShift-effort-{}-{at}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("ai-service-v1.json"))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let side = Rules::file(&self.0);
        if side.exists() {
            fs::remove_file(side).unwrap();
        }
        if self.0.exists() {
            fs::remove_file(&self.0).unwrap();
        }
        fs::remove_dir(self.0.parent().unwrap()).unwrap();
    }
}
fn rule(mode: &str, levels: &[&str]) -> Rule {
    Rule {
        config: custom(),
        mode: mode.into(),
        levels: levels.iter().map(|v| v.to_string()).collect(),
    }
}
#[test]
fn custom_rule_is_scoped_and_defaults_remain_usable_after_damage() {
    let file = Temp::new();
    let path = &file.0;
    Preferences::default()
        .apply(path, 1, Some(custom()), "")
        .unwrap();
    let original = fs::read(path).unwrap();
    let mut rules = Rules::read(path).unwrap();
    rules
        .update(1, rule("manual", &["quick", "deep-2"]))
        .unwrap();
    assert_eq!(rules.update(1, rule("auto", &[])), Err("stale"));
    write_record(&Rules::file(path), &rules).unwrap();
    let mut r = task("connection", json!("ping"));
    r.effort = Some("deep-2".into());
    let cache = Discovery::default();
    r.effort_revision = Some(1);
    assert_eq!(cache.prepare(path, &mut r), Err("effort_changed"));
    r.effort_revision = Some(2);
    cache.prepare(path, &mut r).unwrap();
    assert_eq!(r.payload().unwrap().unwrap()["reasoning_effort"], "deep-2");
    r.config.api = "responses".into();
    assert_eq!(cache.prepare(path, &mut r), Err("effort_changed"));
    r.config = custom();
    r.config.proxy_port = Some(10808);
    assert_eq!(cache.prepare(path, &mut r), Err("effort_changed"));
    r.config = custom();
    rules.update(2, rule("disabled", &[])).unwrap();
    write_record(&Rules::file(path), &rules).unwrap();
    r.effort_revision = Some(3);
    assert_eq!(cache.prepare(path, &mut r), Err("effort_changed"));
    rules.update(3, rule("auto", &[])).unwrap();
    assert!(rules.items.is_empty());
    fs::write(Rules::file(path), b"{").unwrap();
    assert!(Info::load(path).effort_unavailable);
    assert_eq!(cache.prepare(path, &mut r), Err(STORAGE));
    r.effort = None;
    cache.prepare(path, &mut r).unwrap();
    assert!(r
        .payload()
        .unwrap()
        .unwrap()
        .get("reasoning_effort")
        .is_none());
    assert_eq!(fs::read(path).unwrap(), original);
}
#[test]
fn provider_metadata_is_bounded_and_cannot_change_destinations() {
    let file = Temp::new();
    let reply = json!({"data":[
        {"id":"fixture","supported_reasoning_efforts":["custom","high","custom"],"private":"ignored"},
        {"id":"other","capabilities":{"effort":{"supported":true,"max":{"supported":true},"low":{"supported":true},"high":{"supported":false}}}},
        {"id":"bad","reasoning_efforts":["\n", "low"]},{"id":"unknown","reasoning":true},
        {"id":"empty","capabilities":{"effort":{"supported":false}}}
    ]});
    let cache = Discovery::from_list(&custom(), &reply);
    assert_eq!(cache.by_model.len(), 3);
    assert_eq!(cache.by_model["other"], ["low", "max"]);
    assert!(cache.by_model["empty"].is_empty());
    assert!(!cache.listing(json!([])).to_string().contains("private"));
    let mut r = task("connection", json!("ping"));
    r.effort = Some("custom".into());
    cache.prepare(&file.0, &mut r).unwrap();
    assert_eq!(r.payload().unwrap().unwrap()["reasoning_effort"], "custom");
    r.key = "other-account".into();
    assert_eq!(cache.prepare(&file.0, &mut r), Err("effort_changed"));
    r.key.clear();
    r.config.base_url = "https://another.test/v1".into();
    assert_eq!(cache.prepare(&file.0, &mut r), Err("effort_changed"));
    let forged = json!({"task":"connection","config":custom(),"key":"","input":"ping","ticket":"test","effort":"high","approvedEffort":true});
    assert!(serde_json::from_value::<Exchange>(forged).is_err());
}
#[test]
fn explicit_disable_wins_even_near_the_end_of_a_large_catalog() {
    let file = Temp::new();
    let mut r = task("connection", json!("ping"));
    r.config.base_url = "https://api.openai.com/v1".into();
    r.config.model = "gpt-5".into();
    r.effort = Some("high".into());
    let mut rows = (0..300)
        .map(|id| json!({"id":format!("test-{id}"),"reasoning_efforts":["high"]}))
        .collect::<Vec<_>>();
    rows.push(json!({"id":"gpt-5","capabilities":{"effort":{"supported":false}}}));
    let cache = Discovery::from_list(&r.config, &json!({"data":rows}));
    assert!(builtin(&r.config, "high"));
    assert_eq!(cache.prepare(&file.0, &mut r), Err("effort_changed"));
}

#[test]
fn pi_is_checked_in_its_child_and_cannot_use_custom_rules() {
    let file = Temp::new();
    let mut r = task("connection", json!("ping"));
    r.config.source = "pi".into();
    r.config.provider = "fixture".into();
    r.config.auth = "pi".into();
    r.effort = Some("high".into());
    let mut invalid = rule("manual", &["high"]);
    invalid.config = r.config.clone();
    assert_eq!(invalid.validate(), Err("invalid"));
    Discovery::default().prepare(&file.0, &mut r).unwrap();
    assert!(r.payload().is_ok());
    r.effort = Some("bad value".into());
    assert_eq!(
        Discovery::default().prepare(&file.0, &mut r),
        Err("invalid")
    );
}

#[test]
fn reject_invalid_rules_and_split_catalog_by_protocol() {
    for r in [
        rule("manual", &[]),
        rule("other", &["high"]),
        rule("manual", &["low", "low"]),
        rule("manual", &["a b"]),
        rule("disabled", &["high"]),
        rule("manual", &["✨"]),
        rule("manual", &["0low"]),
    ] {
        assert_eq!(r.validate(), Err("invalid"));
    }
    let mut c = custom();
    c.base_url = "https://api.openai.com/v1".into();
    c.model = "gpt-6.3-astra".into();
    assert!(builtin(&c, "xhigh") && !builtin(&c, "max"));
    c.api = "responses".into();
    assert!(builtin(&c, "max"));
    c.model = "gpt-6.2-sol".into();
    assert!(!builtin(&c, "none"));
    c.model = "gpt-5.4-mini".into();
    assert!(builtin(&c, "none"));
}
