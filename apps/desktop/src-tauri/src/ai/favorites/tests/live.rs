//! Manual acceptance. Drive Vue against the real request and storage code via
//! stdin/stdout, without changing the desktop's library or launching browsers.
use super::*;
use std::io::{self, BufRead};

const PRIMARY: &str = "gpt-6.2-sol";
const ALTERNATES: &[&str] = &["gpt-5.4-mini", "gpt-5.4-nano", "gpt-5-mini", "gpt-5-nano"];

fn receipt(reply: &Value, request: &Exchange) -> (u64, u64) {
    let model = reply["model"].as_str().expect("missing returned model");
    let suffix = model
        .strip_prefix(&request.config.model)
        .expect("unexpected returned model");
    assert!(
        suffix.is_empty()
            || (suffix.len() == 11
                && suffix.starts_with('-')
                && suffix.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    );
    let effort = reply["reasoning"]["effort"].as_str().unwrap_or("absent");
    assert!(matches!(
        effort,
        "absent" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh"
    ));
    if let Some(wanted) = &request.effort {
        assert!(effort == wanted);
    }
    let usage = &reply["usage"];
    let input = usage["input_tokens"].as_u64().unwrap();
    let output = usage["output_tokens"].as_u64().unwrap();
    let total = usage["total_tokens"].as_u64().unwrap();
    let reasoning = usage["output_tokens_details"]["reasoning_tokens"].as_u64();
    assert_eq!(input.checked_add(output), Some(total));
    assert!(reasoning.is_none_or(|tokens| tokens <= output));
    println!("EVIDENCE model={model} effort={effort} in={input} out={output} total={total} reasoning={reasoning:?}");
    (input, output)
}

#[test]
#[ignore = "paid opt-in: one OpenAI list and at most seven synthetic generations via 10808"]
fn approved_switching() {
    assert!(std::env::var("LAPRASHIFT_APPROVED_SWITCH").is_ok_and(|s| s == "openai-synthetic-only"));
    let mode = std::env::var("LAPRASHIFT_TEST_SWITCH").unwrap();
    assert!(matches!(
        mode.as_str(),
        "full" | "switch" | "effort" | "monitor" | "dynamic"
    ));
    let source = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("io.github.poryatlas.laprashift")
        .join("ai-service-v1.json");
    let saved = Preferences::read(&source).unwrap();
    let primary = saved.current.clone().unwrap();
    assert!(
        primary.source == "custom"
            && primary.provider == "custom"
            && primary.auth == "bearer"
            && primary.api == "responses"
            && primary.proxy_port == Some(10808)
            && primary.base_url == "https://api.openai.com/v1"
            && primary.model == PRIMARY
    );
    let dir = Fixture::new();
    let file = dir.0.as_path();
    Preferences {
        current: Some(primary.clone()),
        revision: saved.revision,
        credentials: BTreeMap::from([(
            primary.base_url.clone(),
            saved.credentials[&primary.base_url],
        )]),
        ..Default::default()
    }
    .write(file)
    .unwrap();
    let mut alt = None;
    let mut list = primary.clone();
    list.model.clear();
    let mut plan = vec![("models", false, None)];
    if mode != "effort" {
        plan.extend([("connection", false, None), ("connection", true, None)]);
    }
    if mode != "switch" {
        for level in ["low", "medium", "high"] {
            plan.push(("tabs", false, Some(level)));
        }
    }
    if mode != "effort" {
        plan.extend([("tabs", true, None), ("tabs", false, None)]);
    }
    if mode == "monitor" {
        plan = ["low", "medium", "high"]
            .map(|level| ("monitor", false, Some(level)))
            .to_vec();
    }
    if mode == "dynamic" {
        plan = vec![
            ("models", false, None),
            ("tabs", false, Some("low")),
            ("tabs", false, None),
            ("tabs", true, Some("none")),
            ("tabs", true, Some("xhigh")),
            ("tabs", false, Some("high")),
        ];
    }
    let mut plan = plan.into_iter().enumerate();
    let mut changes = ["manual", "disabled", "auto"].into_iter();
    let mut discovery = effort::Discovery::default();
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let args = &msg["args"];
        let mut prefs = Preferences::read(file).unwrap();
        let result = match msg["cmd"].as_str().unwrap() {
            "ai_status" => Ok(json!(prefs.status().with_library(file))),
            "ai_favorite" => {
                let c: Config = serde_json::from_value(args["config"].clone()).unwrap();
                assert!(args["remove"] == false && alt.as_ref() == Some(&c));
                prefs.check(args["revision"].as_u64().unwrap()).unwrap();
                let mut library = Library::read(file).unwrap();
                library
                    .update(&prefs, args["libraryRevision"].as_u64().unwrap(), c, false)
                    .unwrap();
                write_record(&Library::file(file), &library).unwrap();
                Ok(json!(prefs.status().with_library(file)))
            }
            "ai_effort_save" => {
                assert!(mode == "dynamic" && args["config"] == json!(primary));
                prefs.check(args["revision"].as_u64().unwrap()).unwrap();
                let change = changes.next().unwrap();
                assert!(args["mode"] == change);
                let levels = if change == "manual" {
                    vec!["low".to_owned()]
                } else {
                    vec![]
                };
                assert!(args["levels"] == json!(levels));
                effort::save(
                    file,
                    prefs,
                    args["effortRevision"].as_u64().unwrap(),
                    primary.clone(),
                    change.into(),
                    levels,
                )
                .map(|s| json!(s))
            }
            "ai_save" => {
                let c: Config = serde_json::from_value(args["config"].clone()).unwrap();
                assert!(args["key"] == "" && (c == primary || alt.as_ref() == Some(&c)));
                prefs
                    .apply(file, args["revision"].as_u64().unwrap(), Some(c), "")
                    .map(|s| json!(s.with_library(file)))
            }
            "ai_exchange" => {
                let (index, (task, secondary, effort)) = plan.next().expect("extra call");
                let mut r: Exchange = serde_json::from_value(args["request"].clone()).unwrap();
                let expected = if task == "models" {
                    &list
                } else if secondary {
                    alt.as_ref().unwrap()
                } else {
                    &primary
                };
                assert!(
                    r.key.is_empty()
                        && r.config == *expected
                        && r.task == task
                        && r.effort.as_deref() == effort
                );
                match task {
                    "models" => assert!(r.input.is_none()),
                    "connection" => assert!(
                        r.input == Some(json!("ping")) && prefs.current.as_ref() == Some(expected)
                    ),
                    "tabs" => {
                        assert!(
                            r.input
                                == Some(
                                    json!([{"id":1,"host":"docs.example"},{"id":2,"host":"docs.example"},{"id":3,"host":"news.example"}])
                                )
                        );
                        assert!(prefs.current.as_ref() == Some(&primary));
                        authorize(file, &mut prefs, &r).unwrap();
                    }
                    "monitor" => {
                        assert!(
                            r.input
                                == Some(
                                    json!({"scope":"chrome","minutes":60,"startMiB":2961,"endMiB":4507,"peakMiB":5633,"processes":17,"cpuPercent":null,"samples":61,"missing":0})
                                )
                        );
                        authorize(file, &mut prefs, &r).unwrap();
                    }
                    _ => unreachable!(),
                }
                discovery.prepare(file, &mut r).unwrap();
                let now = Preferences::read(&source).unwrap();
                assert!(
                    now.revision == saved.revision
                        && now.current == saved.current
                        && now.credentials == saved.credentials
                );
                println!(
                    "CALL {} task={task} secondary={secondary} requested={}",
                    index + 1,
                    effort.unwrap_or("default")
                );
                io::stdout().flush().unwrap();
                let mut tokens = None;
                exchange_observed(&prefs, &r, &|| true, |reply| {
                    if task == "models" {
                        discovery = effort::Discovery::from_list(&r.config, reply);
                    } else {
                        tokens = Some(receipt(reply, &r))
                    }
                })
                .map(|value| {
                    if task == "models" {
                        let ids = value.as_array().unwrap();
                        assert!(ids.iter().any(|id| id == PRIMARY));
                        let model = ALTERNATES
                            .iter()
                            .copied()
                            .find(|m| ids.iter().any(|id| id == m))
                            .expect("no eligible alternate");
                        alt = Some(Config {
                            model: model.into(),
                            ..primary.clone()
                        });
                        json!([PRIMARY, model])
                    } else {
                        let (input, output) = tokens.unwrap();
                        assert!(value["inputTokens"] == input && value["outputTokens"] == output);
                        value
                    }
                })
            }
            "done" => {
                assert!(plan.next().is_none() && prefs.current == Some(primary));
                assert!(mode != "dynamic" || changes.next().is_none());
                return;
            }
            _ => panic!("unsupported command"),
        };
        let payload = match result {
            Ok(value) => json!({"value":value}),
            Err(code) => json!({"error":code}),
        };
        println!("QA {payload}");
        io::stdout().flush().unwrap();
    }
    panic!("driver disconnected");
}
