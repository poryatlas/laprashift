use super::*;
use serde_json::{json, Value};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

mod reconnect;

#[test]
#[ignore = "isolated Chrome for Testing only, with the packaged sibling connector"]
fn isolated_cft_reconnect() {
    run(reconnect::verify());
}

#[test]
fn chrome_commands_are_enabled_for_the_main_window() {
    let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let capabilities = config["app"]["security"]["capabilities"]
        .as_array()
        .unwrap();
    let main = capabilities
        .iter()
        .find(|cap| cap["identifier"] == "main")
        .unwrap();
    assert_eq!(main["windows"], json!(["main"]));
    let allowed = main["permissions"].as_array().unwrap();
    for command in [
        "status",
        "memory",
        "history",
        "history-control",
        "registration",
        "link",
        "action",
        "schedule",
        "schedule-preview",
        "schedule-status",
    ] {
        assert!(allowed.contains(&json!(format!("allow-chrome-{command}"))));
    }
}

pub(super) fn fixture(n: u32) -> Value {
    json!({"type":"snapshot","profile":{
        "id":format!("00000000-0000-4000-8000-{n:012}"),"alias":format!("QA {n}"),
        "revision":1,"tabsEnabled":true,
        "proxy":{"control":"available","mode":"system","port":null},
        "windows":[{"id":7,"focused":false,"tabs":[
            {"id":1,"active":true,"title":"One","host":"example.test","pinned":false,"audible":false,
             "grouped":false,"loading":false,"discarded":false,"canDiscard":false,"canClose":false},
            {"id":2,"active":false,"title":"Two","host":"example.test","pinned":false,"audible":false,
             "grouped":false,"loading":false,"discarded":false,"canDiscard":true,"canClose":true}
        ]},{"id":8,"focused":true,"tabs":[]}]
    }})
}
fn action(session: u32, kind: &str, mut rest: Value) -> Action {
    rest["kind"] = kind.into();
    rest["session"] = session.into();
    rest["revision"] = 1.into();
    serde_json::from_value(rest).unwrap()
}
fn organization_fixture() -> Value {
    let mut raw = fixture(7)["profile"].take();
    let tabs = raw["windows"][0]["tabs"].as_array_mut().unwrap();
    tabs[0]["duplicateOf"] = 1.into();
    tabs[1]["duplicateOf"] = 1.into();
    for id in 3..=4 {
        let mut tab = tabs[1].clone();
        tab["duplicateOf"] = Value::Null;
        tab["lastAccessed"] = 1_700_000_000_000u64.into();
        tab["id"] = id.into();
        tabs.push(tab);
    }
    raw
}

const RULE_ID: &str = "abcdeb01-0000-4000-8000-000000000043";
const EVENT_ID: &str = "abcdeb02-0000-4000-8000-000000000043";
fn profile_with_history() -> Value {
    let mut raw = organization_fixture();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    raw["organizer"] = json!({"rules":[{"scope":"page","id":RULE_ID,"at":at,"host":"example.test"}],
        "history":[{"id":EVENT_ID,"at":at,"kind":"closeDuplicates","requested":2,"completed":1,"status":"partial","expiresAt":at+600_000}]});
    for i in 0..2 {
        raw["windows"][0]["tabs"][i]["protection"] = "page".into();
        raw["windows"][0]["tabs"][i]["pageRuleId"] = RULE_ID.into();
    }
    raw
}

#[test]
fn protected_targets_reject_automatic_and_manual_edits_but_can_still_be_located() {
    let raw = profile_with_history();
    let p: Profile = serde_json::from_value(raw.clone()).unwrap();
    assert!(p.valid());
    for (kind, params) in [
        ("closeTab", json!({"windowId":7,"tabIds":[2]})),
        ("discardTab", json!({"windowId":7,"tabIds":[2]})),
        (
            "closeDuplicates",
            json!({"windowId":7,"tabIds":[2],"keepTabId":1}),
        ),
        (
            "discardIdle",
            json!({"windowId":7,"tabIds":[2],"idleMinutes":30}),
        ),
        (
            "classifyTabs",
            json!({"windowId":7,"tabIds":[2,3],"name":"QA"}),
        ),
        (
            "groupTabs",
            json!({"windowId":7,"tabIds":[2,3],"name":"QA"}),
        ),
        ("protectPage", json!({"windowId":7,"tabIds":[2]})),
    ] {
        assert_eq!(
            action(1, kind, params).validate(&p),
            Err("protected"),
            "{kind}"
        );
    }
    for kind in ["activateTab", "protectSite"] {
        assert!(action(1, kind, json!({"windowId":7,"tabIds":[2]}))
            .validate(&p)
            .is_ok());
    }
    let original: Profile = serde_json::from_value(organization_fixture()).unwrap();
    let add = action(1, "protectPage", json!({"windowId":7,"tabIds":[2]}));
    assert_eq!(add.validate(&original), Err("blocked"));
    assert!(add.verified(&p));
    let remove = action(1, "removeRule", json!({"entryId":RULE_ID}));
    assert!(remove.validate(&p).is_ok());
    assert!(!remove.verified(&p) && !remove.verified(&original));
    let mut after = organization_fixture();
    after["organizer"] = json!({"history":[],"rules":[]});
    let after = serde_json::from_value(after).unwrap();
    assert!(remove.verified(&after));
    assert!(add.validate(&after).is_ok());
}

#[test]
fn rejects_inconsistent_matches_extra_fields_and_invalid_history_envelopes() {
    let raw = profile_with_history();
    for (pointer, value) in [
        ("/organizer/rules/0/host", json!("other.test")),
        ("/organizer/rules/0/scope", json!("site")),
        ("/organizer/history/0/id", json!(RULE_ID)),
        ("/organizer/history/0/completed", json!(3)),
        ("/organizer/history/0/expiresAt", json!(1)),
        ("/organizer/history/0/kind", json!("setProxy")),
        ("/organizer/history/0/status", json!("restored")),
        ("/windows/0/tabs/1/protection", Value::Null),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(
            !serde_json::from_value::<Profile>(changed).unwrap().valid(),
            "{pointer}"
        );
    }
    let mut changed = raw;
    changed["organizer"]["rules"][0]["hash"] = "private".into();
    assert!(serde_json::from_value::<Profile>(changed).is_err());
}

#[test]
fn restoring_requires_a_live_matching_entry_and_verifies_consumption() {
    let mut raw = profile_with_history();
    let p: Profile = serde_json::from_value(raw.clone()).unwrap();
    let restore = action(1, "restore", json!({"entryId":EVENT_ID}));
    assert!(restore.validate(&p).is_ok());
    assert!(!restore.verified(&p));
    let clear = action(1, "clearHistory", json!({}));
    assert!(clear.validate(&p).is_ok());
    assert!(!clear.verified(&p));
    assert_eq!(
        action(1, "restore", json!({"entryId":RULE_ID})).validate(&p),
        Err("expired")
    );
    assert_eq!(
        action(1, "restore", json!({"entryId":EVENT_ID,"windowId":7})).validate(&p),
        Err("invalid")
    );
    assert_eq!(
        action(1, "clearHistory", json!({"tabIds":[1]})).validate(&p),
        Err("invalid")
    );
    let row = &mut raw["organizer"]["history"][0];
    row["at"] = 1.into();
    row["expiresAt"] = 600_001.into();
    assert_eq!(
        restore.validate(&serde_json::from_value(raw.clone()).unwrap()),
        Err("expired")
    );
    raw["organizer"]["history"][0]["status"] = "restored".into();
    raw["organizer"]["history"][0]["expiresAt"] = Value::Null;
    let restored: Profile = serde_json::from_value(raw.clone()).unwrap();
    assert!(restored.valid() && restore.verified(&restored));
    assert_eq!(restore.validate(&restored), Err("expired"));
    raw["organizer"]["history"] = json!([]);
    assert!(clear.verified(&serde_json::from_value(raw).unwrap()));
}

#[test]
fn duplicate_groups_require_a_real_leader_and_a_distinct_keeper_in_this_window() {
    let raw = organization_fixture();
    let check = |v| serde_json::from_value::<Profile>(v).unwrap();
    let initial = check(raw.clone());
    assert!(initial.valid());
    let close = |keep, ids: Value| {
        action(
            1,
            "closeDuplicates",
            json!({"windowId":7,"tabIds":ids,"keepTabId":keep}),
        )
    };
    let cmd = close(1, json!([2]));
    assert!(cmd.validate(&initial).is_ok());
    assert!(!cmd.verified(&initial));
    for (keep, ids) in [
        (1, json!([1])),
        (3, json!([2])),
        (1, json!([2, 3])),
        (2, json!([1])),
        (1, json!([2, 2])),
        (999, json!([2])),
    ] {
        assert!(close(keep, ids).validate(&initial).is_err());
    }
    for change in [
        "loading",
        "active",
        "grouped",
        "pinned",
        "discarded",
        "audible",
    ] {
        let mut p = raw.clone();
        p["windows"][0]["tabs"][1][change] = true.into();
        assert!(cmd.validate(&check(p)).is_err());
    }
    let mut p = raw.clone();
    p["windows"][0]["tabs"][0]["loading"] = true.into();
    assert!(cmd.validate(&check(p)).is_err());
    let mut p = raw.clone();
    p["windows"][0]["tabs"][1]["duplicateOf"] = 3.into();
    assert!(!check(p).valid());
    let mut p = raw.clone();
    let tabs = p["windows"][0]["tabs"].as_array_mut().unwrap();
    tabs.remove(1);
    tabs[0]["duplicateOf"] = Value::Null;
    assert!(cmd.verified(&check(p.clone())));
    p["windows"][0]["tabs"].as_array_mut().unwrap().remove(0);
    assert!(!cmd.verified(&check(p)));
}

#[test]
fn automatic_groups_and_idle_batches_require_eligible_targets_and_matching_readback() {
    let read = |v: Value| serde_json::from_value::<Profile>(v).unwrap();
    let raw = organization_fixture();
    let classify = action(
        1,
        "classifyTabs",
        json!({"windowId":7,"tabIds":[3,4],"name":"QA"}),
    );
    let discard = |mins| {
        action(
            1,
            "discardIdle",
            json!({"windowId":7,"tabIds":[3,4],"idleMinutes":mins}),
        )
    };
    for cmd in [&classify, &discard(120)] {
        assert!(cmd.validate(&read(raw.clone())).is_ok());
        assert!(!cmd.verified(&read(raw.clone())));
        let mut after = raw.clone();
        for i in 2..4 {
            after["windows"][0]["tabs"][i][if cmd.kind == "classifyTabs" {
                "grouped"
            } else {
                "discarded"
            }] = true.into();
        }
        assert!(cmd.verified(&read(after)));
    }
    assert!(discard(29).validate(&read(raw.clone())).is_err());
    let mut v = raw.clone();
    v["windows"][0]["tabs"][2]["host"] = "other.test".into();
    assert!(classify.validate(&read(v)).is_err());
    for last in [Value::Null, json!(0), json!(8_639_999_999_999_999u64)] {
        let mut v = raw.clone();
        v["windows"][0]["tabs"][2]["lastAccessed"] = last;
        assert!(discard(60).validate(&read(v)).is_err());
    }
    let mut v = raw;
    v["windows"][0]["tabs"][2]["canDiscard"] = false.into();
    assert!(discard(60).validate(&read(v)).is_err());
}
#[test]
fn only_expected_fields_and_bounded_profiles_are_accepted() {
    let p = fixture(1)["profile"].clone();
    let parse = |v| serde_json::from_value::<Profile>(v).is_ok_and(|p| p.valid());
    assert!(parse(p.clone()));
    for (key, bad) in [
        ("/alias", json!("a\u{202e}b")),
        ("/tabsEnabled", json!(false)),
        ("/revision", json!(0)),
        ("/windows/0/tabs/0/host", json!("example.test/hidden")),
        ("/windows/1/id", json!(7)),
        ("/windows/0/tabs/1/id", json!(1)),
        ("/extra", json!("ignored")),
    ] {
        let mut q = p.clone();
        if key == "/extra" {
            q["url"] = bad
        } else {
            *q.pointer_mut(key).unwrap() = bad;
        }
        assert!(!parse(q));
    }
    assert!(transport::size(0).is_err() && transport::size(transport::MAX_FRAME + 1).is_err());
    assert!(transport::size(transport::MAX_FRAME).is_ok());
}
#[test]
fn tab_scope_and_proxy_ownership_are_checked_before_dispatch() {
    let mut p: Profile = serde_json::from_value(fixture(1)["profile"].clone()).unwrap();
    let tab = |kind, id| action(1, kind, json!({"windowId":7,"tabIds":[id]}));
    assert_eq!(tab("closeTab", 1).validate(&p), Err("protected"));
    assert_eq!(tab("discardTab", 2).validate(&p), Ok(()));
    assert_eq!(tab("closeTab", 3).validate(&p), Err("stale"));
    for ids in [json!([1]), json!([1, 1])] {
        assert_eq!(
            action(
                1,
                "groupTabs",
                json!({"windowId":7,"tabIds":ids,"name":"QA"})
            )
            .validate(&p),
            Err("invalid")
        );
    }
    assert_eq!(
        action(
            1,
            "groupTabs",
            json!({"windowId":7,"tabIds":[1,2],"name":"QA"})
        )
        .validate(&p),
        Ok(())
    );
    assert_eq!(
        action(
            1,
            "moveTab",
            json!({"windowId":7,"tabIds":[2],"targetWindowId":8})
        )
        .validate(&p),
        Ok(())
    );
    p.tabs_enabled = false;
    assert_eq!(tab("activateTab", 2).validate(&p), Err("blocked"));
    for control in ["policy", "other"] {
        p.proxy.control = control.into();
        assert_eq!(
            action(1, "setProxy", json!({"mode":"direct"})).validate(&p),
            Err("blocked")
        );
    }
}
pub(super) async fn send(pipe: &mut NamedPipeClient, msg: &Value) {
    write_frame(pipe, msg.to_string().as_bytes()).await.unwrap();
}
pub(super) async fn read(pipe: &mut NamedPipeClient) -> Value {
    let bytes = timeout(Duration::from_secs(3), read_frame(pipe))
        .await
        .unwrap()
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
pub(super) async fn attach(name: &str, n: u32) -> (NamedPipeClient, u32) {
    let mut pipe = ClientOptions::new().open(name).unwrap();
    send(&mut pipe, &fixture(n)).await;
    let msg = read(&mut pipe).await;
    assert_eq!(msg["type"], "ready");
    (pipe, msg["session"].as_u64().unwrap() as u32)
}
pub(super) fn run(future: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future);
}
#[test]
fn local_pipe_sessions_do_not_cross_and_commands_require_a_fresh_reply() {
    run(async {
        let svc = Service::default();
        let name = format!(r"\\.\pipe\LapraShift-qa-{}", std::process::id());
        let peer = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        svc.lock()
            .unwrap()
            .listen(Arc::downgrade(&svc.0), name.clone(), peer)
            .unwrap();
        let (_a, first) = attach(&name, 1).await;
        let (mut b, second) = attach(&name, 2).await;
        let mut duplicate = ClientOptions::new().open(&name).unwrap();
        send(&mut duplicate, &fixture(1)).await;
        assert!(timeout(Duration::from_secs(2), read_frame(&mut duplicate))
            .await
            .unwrap()
            .is_err());
        assert_eq!(svc.lock().unwrap().list((true, false)).profiles.len(), 2);
        assert_eq!(
            svc.execute(action(first, "disconnect", json!({})), || false)
                .await,
            Err("hidden")
        );
        let closed = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert_eq!(
            svc.execute(
                action(first, "setProxy", json!({"mode":"local","port":closed})),
                || true
            )
            .await,
            Err("port_closed")
        );
        let bridge = svc.clone();
        let command = tokio::spawn(async move {
            bridge
                .execute(action(second, "setProxy", json!({"mode":"direct"})), || {
                    true
                })
                .await
        });
        let message = read(&mut b).await;
        assert!(message.get("session").is_none());
        assert_eq!(message["kind"], "setProxy");
        assert_eq!(
            svc.execute(action(second, "refresh", json!({})), || true)
                .await,
            Err("busy")
        );
        let mut next = fixture(2);
        next["profile"]["revision"] = 2.into();
        next["request"] = message["request"].clone();
        send(&mut b, &next).await;
        send(
            &mut b,
            &json!({"type":"result","request":message["request"],"ok":true}),
        )
        .await;
        assert_eq!(command.await.unwrap(), Err("verify"));
        assert_eq!(
            svc.execute(action(second, "newWindow", json!({})), || true)
                .await,
            Err("stale")
        );
        svc.execute(action(first, "disconnect", json!({})), || true)
            .await
            .unwrap();
        let (_again, third) = attach(&name, 1).await;
        assert_ne!(first, third);
        next.as_object_mut().unwrap().remove("request");
        assert_eq!(
            svc.execute(action(first, "refresh", json!({})), || true)
                .await,
            Err("offline")
        );
        let bridge = svc.clone();
        let command = tokio::spawn(async move {
            bridge
                .execute(action(second, "refresh", json!({})), || true)
                .await
        });
        let message = read(&mut b).await;
        // A concurrent broadcast is not the readback of our command.
        send(&mut b, &next).await;
        send(
            &mut b,
            &json!({"type":"result","request":message["request"],"ok":true}),
        )
        .await;
        assert_eq!(command.await.unwrap(), Err("offline"));
        svc.lock().unwrap().stop();
        assert!(svc.lock().unwrap().clients.is_empty());
    })
}

#[test]
#[ignore = "Stage this test exe as LapraShift.exe beside the release connector in a fresh directory"]
fn packaged_native_stdio_round_trip() {
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let file = std::env::current_exe().unwrap();
    assert_eq!(file.file_name().unwrap(), "LapraShift.exe");
    let host = file.with_file_name(registration::HOST);
    let launch = |origin: &str| {
        Command::new(&host)
            .arg(origin)
            .arg("--parent-window=0")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    run(async {
        let svc = Service::default();
        svc.lock()
            .unwrap()
            .listen(
                Arc::downgrade(&svc.0),
                transport::name().unwrap(),
                registration::HOST.into(),
            )
            .unwrap();
        let mut other = launch("chrome-extension://unregistered/");
        let mut child = launch(transport::ORIGIN);
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let io = tokio::task::spawn_blocking(move || {
            let mut send = |msg: Value| {
                let bytes = msg.to_string();
                input
                    .write_all(&(bytes.len() as u32).to_le_bytes())
                    .unwrap();
                input.write_all(bytes.as_bytes()).unwrap();
                input.flush().unwrap();
            };
            let mut read = || {
                let mut prefix = [0; 4];
                output.read_exact(&mut prefix).unwrap();
                let mut bytes =
                    vec![0; transport::size(u32::from_le_bytes(prefix) as usize).unwrap()];
                output.read_exact(&mut bytes).unwrap();
                serde_json::from_slice::<Value>(&bytes).unwrap()
            };
            send(fixture(1));
            assert_eq!(read()["type"], "ready");
            let cmd = read();
            assert_eq!(cmd["kind"], "setProxy");
            let mut after = fixture(1);
            after["profile"]["revision"] = 2.into();
            after["profile"]["proxy"] = json!({"mode":"direct","port":null,"control":"ours"});
            after["request"] = cmd["request"].clone();
            send(after);
            send(json!({"type":"result","ok":true,"request":cmd["request"]}));
            assert!(output.read_exact(&mut [0]).is_err());
        });
        let outcome = timeout(WAIT, async {
            loop {
                let id = svc
                    .lock()
                    .unwrap()
                    .list((true, false))
                    .profiles
                    .first()
                    .map(|p| p.session);
                if let Some(id) = id {
                    return svc
                        .execute(action(id, "setProxy", json!({"mode":"direct"})), || true)
                        .await;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        svc.lock().unwrap().stop();
        let exited = timeout(Duration::from_secs(3), async {
            while child.try_wait().unwrap().is_none() || other.try_wait().unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        if exited.is_err() {
            let _ = child.kill();
            let _ = other.kill();
        }
        assert!(!other.wait().unwrap().success());
        child.wait().unwrap();
        io.await.unwrap();
        assert_eq!(outcome.unwrap(), Ok(()));
        assert!(exited.is_ok());
    })
}
