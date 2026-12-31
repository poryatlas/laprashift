//! Manual soak, only with tools/chrome-schedule-flow and the packaged sibling bridge.
use super::super::{registration, tests::run, transport};
use super::*;
use crate::launch::batch::Gate;
use std::sync::Arc;
use tokio::time::{sleep, timeout};

#[test]
#[ignore = "isolated Chrome for Testing only, up to four real quarter-hour intervals"]
fn isolated_cft_schedule() {
    let exe = std::env::current_exe().unwrap();
    assert_eq!(exe.file_name().unwrap(), "LapraShift.exe");
    let folder = exe.parent().unwrap();
    assert_eq!(folder.parent(), Some(std::env::temp_dir().as_path()));
    assert!(folder
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("LapraShift-soak-"));
    let mode = std::env::var("LAPRASHIFT_CFT_SOAK").unwrap();
    assert!(matches!(mode.as_str(), "quick" | "realtime" | "hour"));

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
        eprintln!("SOAK ready");
        let (session, window_id, revision, survivor) = timeout(Duration::from_secs(60), async {
            loop {
                sleep(Duration::from_millis(300)).await;
                let s = svc.lock().unwrap();
                let profiles = s.list((false, false)).profiles;
                let [connected] = profiles.as_slice() else {
                    continue;
                };
                let p = &connected.profile;
                assert_eq!(p.alias, "Schedule QA");
                let snapshot = serde_json::to_value(p).unwrap();
                let windows = snapshot["windows"].as_array().unwrap();
                assert_eq!(windows.len(), 2);
                let target = windows
                    .iter()
                    .find(|w| w["tabs"].as_array().unwrap().len() == 10)
                    .unwrap();
                assert!(windows
                    .iter()
                    .all(|w| w["tabs"].as_array().unwrap().iter().all(|t| {
                        t["host"] == "127.0.0.1"
                            && t["title"]
                                .as_str()
                                .is_some_and(|s| s.starts_with("Fixture "))
                    })));
                break (
                    connected.session,
                    target["id"].as_u64().unwrap() as u32,
                    p.revision,
                    target["tabs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|tab| tab["title"] == "Fixture 6")
                        .unwrap()["id"]
                        .as_u64()
                        .unwrap(),
                );
            }
        })
        .await
        .unwrap();
        let settings = Options {
            session,
            window_id,
            group: true,
            duplicates: true,
            idle_minutes: Some(30),
            interval_minutes: 15,
        };
        let quick = mode == "quick";
        let (token, interval, cancel) = {
            let mut s = svc.lock().unwrap();
            let preview = s.preview(settings, revision).unwrap();
            assert_eq!(preview.actions.len(), 1);
            assert_eq!(preview.actions[0].kind, "classifyTabs");
            assert_eq!(preview.actions[0].count(), 5);
            s.start(Change::Start {
                token: preview.token,
                allow_group: true,
            })
            .unwrap()
        };
        assert_eq!(interval, Duration::from_secs(900));
        let started = Instant::now();
        eprintln!("SOAK armed {mode}");
        let client = svc.clone();
        let gate = Gate::default();
        let clock = (!quick).then(|| {
            tokio::spawn(async move { repeat(&client, &gate, token, interval, cancel).await })
        });
        let mut last = None;
        let rounds = if mode == "hour" { 4 } else { 2 };
        for round in 1..=rounds {
            if quick {
                svc.lock()
                    .unwrap()
                    .scheduler
                    .current(token)
                    .unwrap()
                    .next_at = Some(now());
                let result = svc.round(token, &Gate::default()).await;
                assert!(svc.lock().unwrap().finish_round(token, result).unwrap());
            }
            let view = timeout(interval + Duration::from_secs(50), async {
                loop {
                    sleep(Duration::from_millis(500)).await;
                    let view = svc.lock().unwrap().scheduler.view().expect("disconnected");
                    if !view.running && view.last_at != last {
                        break view;
                    }
                }
            })
            .await
            .unwrap();
            eprintln!(
                "SOAK round={round} seconds={} result={} grouped={} review_batches={}",
                started.elapsed().as_secs(),
                view.result.unwrap(),
                view.count,
                view.review.len()
            );
            assert!(view.next_at.is_some());
            assert_eq!(view.count, if round == 1 { 5 } else { 0 });
            if round == 1 || quick {
                assert_eq!(
                    view.result,
                    Some(if round == 1 { "classifyTabs" } else { "empty" })
                );
                assert!(view.review.is_empty());
            } else {
                // The ungrouped sixth page was activated, then left idle for 30 minutes.
                assert_eq!(view.result, Some("review"));
                assert_eq!(view.review.len(), 1);
                let action = serde_json::to_value(&view.review[0]).unwrap();
                assert_eq!(action["kind"], "discardIdle");
                assert_eq!(action["windowId"], window_id);
                assert_eq!(action["tabIds"], serde_json::json!([survivor]));
            }
            if !quick {
                assert!(started.elapsed() >= interval * round);
            }
            last = view.last_at;
        }
        svc.lock().unwrap().scheduler.stop(token).unwrap();
        if let Some(task) = clock {
            timeout(Duration::from_secs(2), task)
                .await
                .unwrap()
                .unwrap();
        }
        assert!(svc.lock().unwrap().scheduler.view().is_none());
        eprintln!("SOAK stopped");
        sleep(Duration::from_secs(3)).await;
        svc.lock().unwrap().stop();
    });
}
