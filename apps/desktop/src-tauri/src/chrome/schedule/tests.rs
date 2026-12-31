use super::super::tests::{attach, fixture, read, run, send};
use super::*;
use crate::launch::batch::Gate;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::net::windows::named_pipe::NamedPipeClient;

fn options(session: u32) -> Options {
    Options {
        session,
        window_id: 7,
        interval_minutes: 15,
        group: true,
        duplicates: true,
        idle_minutes: Some(120),
    }
}

fn profile(at: u64) -> Value {
    let mut p = fixture(1)["profile"].take();
    p["revision"] = 2.into();
    p["organizer"] = json!({"rules":[],"history":[]});
    let tabs = p["windows"][0]["tabs"].as_array_mut().unwrap();
    tabs[0]["duplicateOf"] = 1.into();
    tabs[1]["duplicateOf"] = 1.into();
    tabs[1]["lastAccessed"] = (at - DAY).into();
    for id in 3..=5 {
        let mut tab = tabs[1].clone();
        tab["id"] = id.into();
        tab["duplicateOf"] = Value::Null;
        if id > 3 {
            tab["lastAccessed"] = (at - MINUTE).into();
        }
        tabs.push(tab);
    }
    p
}

fn actions(value: Value, at: u64) -> Value {
    let p: Profile = serde_json::from_value(value).unwrap();
    assert!(p.valid());
    let actions = p.scheduled_actions(options(3), at);
    for action in &actions {
        assert_eq!(action.validate(&p), Ok(()));
    }
    serde_json::to_value(actions).unwrap()
}

#[test]
fn plan_only_considers_this_window_with_independent_categories_and_bounded_batches() {
    let at = now();
    let mut p = profile(at);
    let set = actions(p.clone(), at);
    assert_eq!(set[0]["kind"], "closeDuplicates");
    assert_eq!(set[0]["keepTabId"], 1);
    assert_eq!(set[0]["tabIds"], json!([2]));
    assert_eq!(set[1]["kind"], "discardIdle");
    assert_eq!(set[1]["tabIds"], json!([3]));
    assert_eq!(set[2]["kind"], "classifyTabs");
    assert_eq!(set[2]["tabIds"], json!([4, 5]));
    let tabs = p["windows"][0]["tabs"].as_array_mut().unwrap();
    for id in 6..36 {
        let mut tab = tabs[id % 3 + 1].clone();
        tab["id"] = id.into();
        tabs.push(tab);
    }
    let set = actions(p.clone(), at);
    assert_eq!(set.as_array().unwrap().len(), 3);
    assert!(set
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["tabIds"].as_array().unwrap().len() == LIMIT));
    let p: Profile = serde_json::from_value(p).unwrap();
    let mut config = options(4);
    config.group = false;
    config.duplicates = false;
    let review = p.scheduled_actions(config, at);
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].kind, "discardIdle");
    config.window_id = 8;
    assert!(p.scheduled_actions(config, at).is_empty());
    assert!(!p.can_schedule(99));
}

#[test]
fn skips_unreliable_timestamps_and_never_suggests_a_tie_or_a_newer_copy_for_closure() {
    let at = now();
    let mut p = profile(at);
    p["windows"][0]["tabs"][0]["active"] = false.into();
    for stamp in [Value::Null, (at + 1).into(), (at - DAY).into()] {
        p["windows"][0]["tabs"][0]["lastAccessed"] = stamp.clone();
        p["windows"][0]["tabs"][2]["lastAccessed"] = stamp;
        let set = actions(p.clone(), at);
        assert_ne!(set[0]["kind"], "closeDuplicates");
    }
    p["windows"][0]["tabs"][0]["lastAccessed"] = (at - MINUTE).into();
    assert_eq!(actions(p.clone(), at)[0]["keepTabId"], 1);
    p["windows"][0]["tabs"][1]["lastAccessed"] = (at - DAY + 1).into();
    assert_ne!(actions(p, at)[0]["kind"], "closeDuplicates");
}

#[test]
fn excludes_protected_unstable_and_non_discardable_pages_from_all_categories() {
    let at = now();
    for (key, value) in [
        ("active", json!(true)),
        ("audible", json!(true)),
        ("pinned", json!(true)),
        ("discarded", json!(true)),
        ("loading", json!(true)),
        ("grouped", json!(true)),
        ("canDiscard", json!(false)),
        ("protection", json!("site")),
    ] {
        let mut p = profile(at);
        if key == "protection" {
            p["organizer"]["rules"] = json!([{"id":"00000000-0000-4000-8000-000000000003",
                "scope":"site","host":"example.test","at":at}]);
        }
        for tab in p["windows"][0]["tabs"].as_array_mut().unwrap() {
            tab[key] = value.clone();
        }
        assert_eq!(actions(p, at), json!([]), "{key}");
    }
}

#[test]
fn rejects_unsupported_rules_and_never_accepts_unattended_close_or_discard() {
    let mut config = options(7);
    config.idle_minutes = Some(10);
    assert!(!config.valid());
    config.idle_minutes = None;
    config.group = false;
    config.duplicates = false;
    assert!(!config.valid());
    config.group = true;
    config.interval_minutes = 0;
    assert!(!config.valid());
    let mut payload = serde_json::to_value(options(7)).unwrap();
    payload["allowClose"] = true.into();
    assert!(serde_json::from_value::<Options>(payload).is_err());
    let mut scheduler = Scheduler::default();
    let (cancel, _) = oneshot::channel();
    scheduler.plan = Some(Plan {
        view: View {
            token: 12,
            options: options(7),
            running: true,
            next_at: Some(now()),
            last_at: None,
            result: None,
            count: 0,
            review_at: None,
            review: Vec::new(),
        },
        _cancel: cancel,
    });
    let p: Profile = serde_json::from_value(profile(now())).unwrap();
    let mut batch = p.scheduled_actions(options(7), now());
    for item in &batch[..2] {
        assert_eq!(scheduler.authorize(12, item), Err("blocked"));
    }
    let group = &mut batch[2];
    assert_eq!(scheduler.authorize(12, group), Ok(()));
    group.window_id = Some(8);
    assert_eq!(scheduler.authorize(12, group), Err("blocked"));
    group.window_id = Some(7);
    scheduler.current(12).unwrap().next_at = Some(now() - DAY);
    assert_eq!(scheduler.authorize(12, group), Err("clock"));
    assert_eq!(scheduler.stop(13), Err("stale"));
    scheduler.stop(12).unwrap();
    assert_eq!(scheduler.authorize(12, group), Err("stale"));
}

async fn connect(label: &str) -> (Service, NamedPipeClient, u32) {
    let svc = Service::default();
    let name = format!(
        r"\\.\pipe\LapraShift-schedule-{label}-{}",
        std::process::id()
    );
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
    let (pipe, session) = attach(&name, 1).await;
    (svc, pipe, session)
}

#[test]
fn one_shot_consent_fresh_snapshots_review_invalidation_and_disconnect() {
    run(async {
        let (svc, mut pipe, session) = connect("qa").await;
        let config = options(session);
        let start = |token| Change::Start {
            token,
            allow_group: true,
        };
        let mut current = profile(now());
        let (token, mut cancel) = {
            let mut state = svc.lock().unwrap();
            assert!(matches!(state.preview(config, 1), Err("blocked")));
            state
                .snapshot(
                    session,
                    serde_json::from_value(current.clone()).unwrap(),
                    None,
                )
                .unwrap();
            assert!(matches!(state.preview(config, 1), Err("stale")));
            let token = state.preview(config, 2).unwrap().token;
            assert!(matches!(
                state.start(Change::Start {
                    token,
                    allow_group: false
                }),
                Err("invalid")
            ));
            assert!(matches!(state.start(start(token)), Err("stale")));
            let token = state.preview(config, 2).unwrap().token;
            state.scheduler.draft.as_mut().unwrap().created -= Duration::from_secs(61);
            assert!(matches!(state.start(start(token)), Err("stale")));
            let token = state.preview(config, 2).unwrap().token;
            let (_, interval, cancel) = state.start(start(token)).unwrap();
            assert_eq!(interval, Duration::from_secs(900));
            assert!(matches!(state.preview(config, 2), Err("busy")));
            assert!(state.finish_round(token, Err("busy")).unwrap());
            state.scheduler.current(token).unwrap().next_at = Some(now());
            (token, cancel)
        };
        let client = svc.clone();
        let task = tokio::spawn(async move { client.round(token, &Gate::default()).await });
        let first = read(&mut pipe).await;
        assert_eq!(first["kind"], "refresh");
        assert_eq!(first["revision"], 2);
        current["revision"] = 3.into();
        send(
            &mut pipe,
            &json!({"type":"snapshot","request":first["request"],"profile":current}),
        )
        .await;
        send(
            &mut pipe,
            &json!({"type":"result","request":first["request"],"ok":true}),
        )
        .await;
        let group = read(&mut pipe).await;
        assert_eq!(group["kind"], "classifyTabs");
        assert_eq!(group["revision"], 3);
        assert_eq!(group["tabIds"], json!([4, 5]));
        current["revision"] = 4.into();
        for i in [3, 4] {
            current["windows"][0]["tabs"][i]["grouped"] = true.into();
        }
        send(
            &mut pipe,
            &json!({"type":"snapshot","request":group["request"],"profile":current}),
        )
        .await;
        send(
            &mut pipe,
            &json!({"type":"result","request":group["request"],"ok":true}),
        )
        .await;
        let outcome = task.await.unwrap();
        assert_eq!(outcome, Ok(2));
        let mut state = svc.lock().unwrap();
        assert!(state.finish_round(token, outcome).unwrap());
        let view = state.scheduler.view().unwrap();
        assert_eq!(view.review.len(), 2);
        assert!(view.review.iter().all(|a| a.revision == 4));
        current["revision"] = 5.into();
        current["windows"][0]["focused"] = true.into();
        state
            .snapshot(
                session,
                serde_json::from_value(current.clone()).unwrap(),
                None,
            )
            .unwrap();
        assert!(state.scheduler.view().unwrap().review.is_empty());
        assert_eq!(state.refresh_review(token, 4), Err("stale"));
        state.refresh_review(token, 5).unwrap();
        let fresh = state.scheduler.view().unwrap();
        assert_eq!(fresh.review.len(), 2);
        assert!(fresh
            .review
            .iter()
            .all(|a| a.revision == 5 && a.kind != "classifyTabs"));
        assert_eq!(fresh.next_at, view.next_at);
        let proof = Proof {
            token,
            last_at: fresh.last_at,
            review_at: fresh.review_at.unwrap(),
        };
        let command = &fresh.review[0];
        assert_eq!(
            state.scheduler.consume(proof, &view.review[0]),
            Err("stale")
        );
        assert_eq!(
            state.scheduler.consume(
                Proof {
                    review_at: 1,
                    ..proof
                },
                command
            ),
            Err("stale")
        );
        assert_eq!(
            state.scheduler.consume(
                Proof {
                    last_at: None,
                    ..proof
                },
                command
            ),
            Err("stale")
        );
        assert_eq!(state.scheduler.consume(proof, command), Ok(()));
        assert_eq!(state.scheduler.consume(proof, command), Err("stale"));
        assert!(!state.finish_round(token, Err("partial")).unwrap());
        assert!(state.scheduler.view().unwrap().next_at.is_none());
        current["revision"] = 6.into();
        current["windows"].as_array_mut().unwrap().remove(0);
        state
            .snapshot(session, serde_json::from_value(current).unwrap(), None)
            .unwrap();
        assert!(state.scheduler.token().is_none());
        assert!(matches!(
            cancel.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        let next = state
            .preview(
                Options {
                    window_id: 8,
                    ..config
                },
                6,
            )
            .unwrap()
            .token;
        let _ = state.start(start(next)).unwrap();
        state.disconnect(session);
        assert!(state.scheduler.token().is_none());
        state.stop();
    });
}

async fn answer(pipe: &mut NamedPipeClient, command: &Value, profile: &Value) {
    let request = &command["request"];
    send(
        pipe,
        &json!({"type":"snapshot","request":request,"profile":profile}),
    )
    .await;
    send(pipe, &json!({"type":"result","request":request,"ok":true})).await;
}

fn arm(state: &mut State, session: u32, current: &Value) -> (u32, oneshot::Receiver<()>) {
    let profile: Profile = serde_json::from_value(current.clone()).unwrap();
    let revision = profile.revision;
    state.snapshot(session, profile, None).unwrap();
    let token = state.preview(options(session), revision).unwrap().token;
    let (_, interval, cancel) = state
        .start(Change::Start {
            token,
            allow_group: true,
        })
        .unwrap();
    assert_eq!(interval, Duration::from_secs(900));
    (token, cancel)
}

fn set_due(svc: &Service, token: u32, due: u64) {
    let mut state = svc.lock().unwrap();
    state.scheduler.current(token).unwrap().next_at = Some(due);
}

#[test]
fn clock_rollback_inside_the_period_invalidates_even_a_matching_review() {
    run(async {
        let (svc, _pipe, session) = connect("rollback").await;
        let mut state = svc.lock().unwrap();
        let (token, _cancel) = arm(&mut state, session, &profile(now()));
        state.refresh_review(token, 2).unwrap();
        let view = state.scheduler.current(token).unwrap();
        let created = now() + 5 * MINUTE;
        assert!(view.on_time(now()) && view.on_time(created));
        view.review_at = Some(created);
        let command = view.review[0].clone();
        let proof = Proof {
            token,
            review_at: created,
            last_at: view.last_at,
        };
        assert_eq!(state.scheduler.consume(proof, &command), Err("stale"));
        let view = state.scheduler.current(token).unwrap();
        assert!(view.review_at.is_none() && view.review.is_empty());
        assert!(state.clients[&session].pending.is_none());
        state.stop();
    });
}

#[test]
fn missed_intervals_expire_the_review_and_pause_without_catching_up_even_when_busy() {
    run(async {
        let (svc, _pipe, session) = connect("overdue").await;
        let gate = Gate::default();
        let current = profile(now());
        for busy in [false, true] {
            let (token, cancel) = {
                let mut state = svc.lock().unwrap();
                let (token, cancel) = arm(&mut state, session, &current);
                state.refresh_review(token, 2).unwrap();
                let view = state.scheduler.view().unwrap();
                let due = view.next_at.unwrap();
                let start = due - view.options.period();
                assert!(view.on_time(start) && view.on_time(due));
                assert!(!view.on_time(start - MINUTE));
                assert!(!view.on_time(due + MINUTE));
                let proof = Proof {
                    token,
                    review_at: view.review_at.unwrap(),
                    last_at: view.last_at,
                };
                // The UI can wake before the timer task. Neither rechecking
                // the cached profile nor submitting an old selection is safe.
                state.scheduler.current(token).unwrap().next_at = Some(now() - 2 * DAY);
                assert_eq!(
                    state.scheduler.consume(proof, &view.review[0]),
                    Err("stale")
                );
                assert_eq!(state.refresh_review(token, 2), Err("stale"));
                (token, cancel)
            };
            let _slot = busy.then(|| gate.acquire().unwrap());
            // Fire the production loop immediately with an overdue deadline.
            // No peer replies: a refresh or catch-up attempt would time out.
            tokio::time::timeout(
                Duration::from_secs(3),
                repeat(&svc, &gate, token, Duration::ZERO, cancel),
            )
            .await
            .unwrap();
            let mut state = svc.lock().unwrap();
            let view = state.scheduler.view().unwrap();
            assert_eq!(view.result, Some("clock"));
            assert!(!view.running && view.next_at.is_none());
            assert!(view.review.is_empty() && view.review_at.is_none());
            assert!(state.clients[&session].pending.is_none());
            state.scheduler.stop(token).unwrap();
        }
    });
}

#[test]
fn late_refresh_never_groups_publishes_a_review_or_revives_a_lost_window() {
    run(async {
        for case in ["candidates", "grouped", "closed"] {
            let (svc, mut pipe, session) = connect(case).await;
            let mut current = profile(now());
            let (token, mut cancel) = arm(&mut svc.lock().unwrap(), session, &current);
            set_due(&svc, token, now());
            let client = svc.clone();
            let task = tokio::spawn(async move { client.round(token, &Gate::default()).await });
            let refresh = read(&mut pipe).await;
            assert_eq!(refresh["kind"], "refresh");
            assert_eq!(refresh["revision"], 2);
            // The clock jumps while the refresh is in flight. The reply
            // must be consumed even if its snapshot cancels the plan.
            set_due(&svc, token, now() - DAY);
            current["revision"] = 3.into();
            if case == "grouped" {
                for index in 3..=4 {
                    current["windows"][0]["tabs"][index]["grouped"] = true.into();
                }
            } else if case == "closed" {
                current["windows"].as_array_mut().unwrap().remove(0);
            }
            answer(&mut pipe, &refresh, &current).await;
            let result = tokio::time::timeout(Duration::from_secs(3), task)
                .await
                .unwrap()
                .unwrap();
            let mut state = svc.lock().unwrap();
            assert!(state.clients[&session].pending.is_none());
            assert_eq!(
                state.clients[&session].profile.as_ref().unwrap().revision,
                3
            );
            if case == "closed" {
                assert_eq!(state.finish_round(token, result), Err("stale"));
                assert!(state.scheduler.view().is_none());
                assert!(matches!(
                    cancel.try_recv(),
                    Err(oneshot::error::TryRecvError::Closed)
                ));
            } else {
                if case == "grouped" {
                    // The new snapshot no longer needs the previewed group.
                    assert_eq!(result, Ok(0));
                } else {
                    assert_eq!(result, Err("clock"));
                }
                assert_eq!(state.finish_round(token, result), Ok(false));
                let view = state.scheduler.view().unwrap();
                assert_eq!(view.result, Some("clock"));
                assert!(!view.running && view.next_at.is_none());
                assert!(view.review.is_empty() && view.review_at.is_none());
                assert_eq!(view.count, 0);
            }
        }
    });
}

#[test]
fn late_group_acknowledgement_preserves_count_but_clears_reviews_and_pauses() {
    run(async {
        let (svc, mut pipe, session) = connect("late-group").await;
        let mut current = profile(now());
        let (token, _cancel) = arm(&mut svc.lock().unwrap(), session, &current);
        set_due(&svc, token, now());
        let client = svc.clone();
        let task = tokio::spawn(async move { client.round(token, &Gate::default()).await });
        let refresh = read(&mut pipe).await;
        assert_eq!(refresh["kind"], "refresh");
        answer(&mut pipe, &refresh, &current).await;
        let group = read(&mut pipe).await;
        assert_eq!(group["kind"], "classifyTabs");
        assert_eq!(group["tabIds"], json!([4, 5]));
        set_due(&svc, token, now() - DAY);
        current["revision"] = 3.into();
        for index in 3..=4 {
            current["windows"][0]["tabs"][index]["grouped"] = true.into();
        }
        answer(&mut pipe, &group, &current).await;
        let result = task.await.unwrap();
        assert_eq!(result, Ok(2));
        let mut state = svc.lock().unwrap();
        assert_eq!(state.finish_round(token, result), Ok(false));
        let view = state.scheduler.view().unwrap();
        assert_eq!(view.result, Some("clock"));
        assert_eq!(view.count, 2);
        assert!(view.review.is_empty() && view.review_at.is_none());
        assert!(!view.running && view.next_at.is_none());
        state.stop();
    });
}

#[test]
fn successive_rounds_only_group_once_and_stop_during_slow_refresh_cancels_followup() {
    run(async {
        let (svc, mut pipe, session) = connect("stop-qa").await;
        let gate = Arc::new(Gate::default());
        let mut current = profile(now());
        let (token, _cancel) = arm(&mut svc.lock().unwrap(), session, &current);
        // Simulate two due times without changing the machine clock. Only
        // refresh and one group are allowed on the test pipe. The other
        // actions must remain in the manual queue at the latest revision.
        for expected in [2, 0] {
            set_due(&svc, token, now());
            let client = svc.clone();
            let other = gate.clone();
            let task = tokio::spawn(async move { client.round(token, &other).await });
            let refresh = read(&mut pipe).await;
            assert_eq!(refresh["kind"], "refresh");
            answer(&mut pipe, &refresh, &current).await;
            if expected == 2 {
                let group = read(&mut pipe).await;
                assert_eq!(group["kind"], "classifyTabs");
                assert_eq!(group["windowId"], 7);
                assert_eq!(group["tabIds"], json!([4, 5]));
                current["revision"] = 3.into();
                for index in 3..=4 {
                    current["windows"][0]["tabs"][index]["grouped"] = true.into();
                }
                answer(&mut pipe, &group, &current).await;
            }
            assert_eq!(task.await.unwrap(), Ok(expected));
            let mut state = svc.lock().unwrap();
            assert!(state.finish_round(token, Ok(expected)).unwrap());
            let view = state.scheduler.current(token).unwrap();
            assert_eq!(view.review.len(), 2);
            assert_eq!(view.review[0].kind, "closeDuplicates");
            assert_eq!(view.review[1].kind, "discardIdle");
            assert!(view.review.iter().all(|action| action.revision == 3));
        }
        // A third refresh would find new candidates, but Stop must win.
        current = profile(now());
        current["revision"] = 4.into();
        set_due(&svc, token, now());
        let client = svc.clone();
        let other = gate.clone();
        let task = tokio::spawn(async move { client.round(token, &other).await });
        let first = read(&mut pipe).await;
        assert_eq!(first["kind"], "refresh");
        {
            let _slot = gate.acquire().unwrap();
            svc.lock().unwrap().scheduler.stop(token).unwrap();
        }
        answer(&mut pipe, &first, &current).await;
        assert_eq!(task.await.unwrap(), Err("stale"));
        let state = &mut *svc.lock().unwrap();
        assert!(state.clients[&session].pending.is_none());
        state.stop();
    });
}
