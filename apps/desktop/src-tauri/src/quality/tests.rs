use super::*;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;

fn local(interval: u16) -> Config {
    Config {
        target: Target::Local,
        archive: false,
        port: 10808,
        interval,
    }
}

impl Session {
    fn complete(&mut self, reading: Reading, journal: Option<&Journal>) {
        if let Some(point) = self.accept(reading) {
            let saved = journal.is_some_and(|db| db.record(&point).is_ok());
            self.archived(point, saved);
        }
    }
}

#[test]
fn delayed_archive_never_blocks_stop_or_loses_an_accepted_probe() {
    for saved in [true, false] {
        let svc = Service::default();
        svc.lock().unwrap().view.current = Some(Session::new(
            1,
            Config {
                archive: true,
                ..local(30)
            },
        ));
        let worker = svc.clone();
        let (writing, wait) = mpsc::channel();
        let (resume, release) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            worker.complete(1, Reading::empty(now(), Some("port_closed")), |_| {
                writing.send(()).unwrap();
                release.recv_timeout(Duration::from_secs(3)).unwrap();
                saved
            })
        });
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(svc.0.inner.try_lock().is_ok());
        assert!(svc.writing());
        let before = svc.view().unwrap();
        assert_eq!(before.current.unwrap().readings.len(), 1);
        let stopped = svc.stop(1).unwrap().current.unwrap();
        assert!(!stopped.running && stopped.probing && svc.archiving());
        assert!(matches!(svc.clear(1), Err("quality_busy")));
        assert!(matches!(
            svc.start(local(0), Some(1), || {}, |_, _| unreachable!()),
            Err("quality_busy")
        ));
        resume.send(()).unwrap();
        assert!(!thread.join().unwrap().unwrap());
        assert!(!svc.writing());
        let done = svc.view().unwrap();
        assert!(done.revision > before.revision);
        let session = done.current.unwrap();
        assert!(!session.running && !session.probing && !svc.archiving());
        assert_eq!(session.readings.len(), 1);
        assert_eq!(session.archive_error, !saved);
        assert_eq!(session.recent.len(), usize::from(!saved));
        assert!(svc.clear(1).unwrap().current.is_none());
    }
}

pub(crate) fn rollover(journal: &Journal, archive: bool, start: u64) -> Recent {
    let service = Service::default();
    let mut session = Session::new(
        1,
        Config {
            archive,
            ..local(30)
        },
    );
    for i in 0..=120 {
        let mut reading = Reading::empty(start + i * 30_000, (i == 0).then_some("port_closed"));
        if i != 0 {
            reading.tcp_ms = Some(2.0);
        }
        session.complete(reading, Some(journal));
    }
    assert!(session.readings_trimmed && !session.archive_error);
    assert_eq!(session.readings.len(), 120);
    service.lock().unwrap().view.current = Some(session);
    service.recent().unwrap()
}

// Drive the production TCP and archival paths without disrupting any real
// application. Only this fixture's listener is taken offline and restored.
pub(crate) fn archived_loopback_recovery(journal: &Journal) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let config = Config {
        archive: true,
        port: addr.port(),
        ..local(30)
    };
    let mut session = Session::new(1, config);
    drop(listener);
    let read = || measure(config, || true, |_, _, _| unreachable!());
    for _ in 0..3 {
        let p = read();
        assert!(matches!(p.error, Some("port_closed" | "port_timeout")));
        session.complete(p, Some(journal));
    }
    assert!(session.alert);
    let listener = TcpListener::bind(addr).unwrap();
    let p = read();
    assert!(p.error.is_none());
    session.complete(p, Some(journal));
    drop(listener.accept().unwrap());
    assert!(!session.alert && !session.archive_error && session.recent.is_empty());
}

#[test]
fn journal_keeps_real_observations_and_drops_cancelled_or_synthetic_points() {
    let mut s = Session::new(1, local(30));
    for i in [1, 2, 3, 4, 10] {
        let mut p = Reading::empty(i * 30_000, (i < 4).then_some("port_closed"));
        p.tcp_ms = Some(2.0);
        s.complete(p, None);
    }
    assert_eq!(s.recent.len(), 5);
    assert_eq!(s.readings.len(), 10);
    assert!(s.recent[2].alert && s.recent[3].recovery && s.recent[4].gap);
    s.running = false;
    s.complete(Reading::empty(330_000, Some("port_timeout")), None);
    assert_eq!(s.recent.len(), 5);
    let mut config = local(0);
    config.archive = true;
    let mut s = Session::new(2, config);
    s.complete(Reading::empty(330_000, Some("probe_unavailable")), None);
    assert!(s.archive_error && !s.running && s.recent.len() == 1);
}

#[test]
fn accepts_only_explicit_cadences_and_known_destinations() {
    for interval in [0, 30, 60, 300] {
        assert_eq!(local(interval).validate(), Ok(()));
    }
    assert_eq!(local(1).validate(), Err("quality_interval"));
    assert_eq!(
        Config {
            port: 0,
            ..local(60)
        }
        .validate(),
        Err("invalid_port")
    );
    for untrusted in [
        r#"{"port":443,"target":"example.net","interval":30}"#,
        r#"{"port":443,"target":"local","interval":30,"host":"example.net"}"#,
        r#"{"port":443,"target":"microsoft","interval":30,"path":"/"}"#,
    ] {
        assert!(serde_json::from_str::<Config>(untrusted).is_err());
    }
    assert!(local(0).confirmation().is_none());
    let mut config = local(30);
    config.target = Target::Cloudflare;
    let message = config.confirmation().unwrap();
    assert!(message.contains("https://www.cloudflare.com/robots.txt"));
    assert!(message.contains("127.0.0.1:10808"));
    assert!(message.contains("30 秒"));
}

#[test]
fn local_connection_and_remote_result_have_distinct_evidence() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut config = Config {
        port: listener.local_addr().unwrap().port(),
        ..local(0)
    };
    let sample = measure(
        config,
        || true,
        |_, _, _| panic!("local must not send an HTTP request"),
    );
    assert!(sample.tcp_ms.is_some() && sample.elapsed_ms.is_none());
    assert_eq!(sample.error, None);
    drop(listener.accept().unwrap());
    config.target = Target::Microsoft;
    for (result, expected) in [
        (Ok(204), None),
        (Ok(301), Some("unexpected_status")),
        (Ok(503), Some("http_status")),
        (Err("timeout"), Some("timeout")),
        (Err("tls"), Some("tls")),
    ] {
        let sample = measure(
            config,
            || true,
            |port, target, may_send| {
                assert_eq!(target, Target::Microsoft);
                assert_eq!(port, config.port);
                assert!(may_send());
                result
            },
        );
        drop(listener.accept().unwrap());
        assert_eq!(sample.error, expected);
        assert_eq!(sample.status, result.ok());
        assert!(sample.tcp_ms.is_some() && sample.elapsed_ms.is_some());
    }
    let checks = std::cell::Cell::new(0);
    let cancelled = measure(
        config,
        || {
            checks.set(checks.get() + 1);
            checks.get() == 1
        },
        |_, _, _| panic!("cancelled between phases"),
    );
    assert!(cancelled.elapsed_ms.is_none());
    let (connection, _) = listener.accept().unwrap();
    config.port = connection.peer_addr().unwrap().port();
    let failed = measure(
        config,
        || true,
        |_, _, _| panic!("TCP failure must block HTTPS"),
    );
    assert!(matches!(failed.error, Some("port_closed" | "port_timeout")));
    assert!(failed.elapsed_ms.is_none());
}

#[test]
fn stale_tcp_blocks_https_setup_and_expiry_during_setup_blocks_send() {
    use std::cell::Cell;

    let config = Config {
        target: Target::Cloudflare,
        ..local(0)
    };
    for (tcp_end, send_at, expected_opens, expected_sends) in [
        (100, 100, 1, 1),
        (30_099, 30_099, 1, 1),
        (30_100, 30_100, 0, 0),
        (3_600_100, 3_600_100, 0, 0),
        (99, 99, 0, 0),
        (30_099, 30_100, 1, 0),
        (100, 99, 1, 0),
    ] {
        let clock = Cell::new(100);
        let (mut connects, mut opens, mut sends) = (0, 0, 0);
        let sample = measure_with(
            config,
            || true,
            || clock.get(),
            |_| {
                connects += 1;
                clock.set(tcp_end);
                Ok(())
            },
            |_, _, may_send| {
                opens += 1;
                clock.set(send_at);
                if !may_send() {
                    return Err("quality_cancelled");
                }
                sends += 1;
                Ok(204)
            },
        );
        assert_eq!(
            (connects, opens, sends),
            (1, expected_opens, expected_sends)
        );
        let mut s = Session::new(1, config);
        s.complete(sample, None);
        assert!(!s.running && !s.probing && !s.alert);
        assert_eq!(s.readings.len(), 1);
        let r = &s.readings[0];
        if expected_sends == 0 {
            assert_eq!(r.at, clock.get());
            assert_eq!(r.error, Some("missing"));
            assert!(r.tcp_ms.is_none() && r.elapsed_ms.is_none() && r.status.is_none());
            assert_eq!(s.failures, 0);
            assert_eq!(s.events.back().unwrap().kind, "gap");
        } else {
            assert_eq!((r.at, r.status, r.error), (100, Some(204), None));
            assert!(r.tcp_ms.is_some() && r.elapsed_ms.is_some());
        }
    }
}

#[test]
fn stop_during_https_setup_discards_the_probe_even_after_suspend() {
    use std::cell::Cell;

    let config = Config {
        target: Target::Microsoft,
        archive: true,
        ..local(300)
    };
    let svc = Service::default();
    svc.lock().unwrap().view.current = Some(Session::new(1, config));
    let clock = Cell::new(100);
    let result = measure_with(
        config,
        || svc.lock().unwrap().match_active(1),
        || clock.get(),
        |_| Ok(()),
        |_, _, may_send| {
            svc.stop(1).unwrap();
            clock.set(30_100);
            assert!(!may_send());
            Err("quality_cancelled")
        },
    );
    assert!(!svc.complete(1, result, |_| unreachable!()).unwrap());
    let s = svc.view().unwrap().current.unwrap();
    assert!(!s.running && !s.probing && s.readings.is_empty() && s.recent.is_empty());
    assert_eq!(s.events.len(), 2);
    assert_eq!(s.events.back().unwrap().kind, "stopped");
}

#[test]
fn local_resource_and_permission_errors_are_not_evidence_of_port_failure() {
    use std::io::ErrorKind::*;
    assert_eq!(tcp_error(ConnectionRefused), "port_closed");
    assert_eq!(tcp_error(TimedOut), "port_timeout");
    let mut s = Session::new(1, local(30));
    for (i, kind) in [PermissionDenied, OutOfMemory, AddrNotAvailable, Other]
        .into_iter()
        .enumerate()
    {
        s.finish(Reading::empty(i as u64 * 30_000, Some(tcp_error(kind))));
    }
    assert!(s.readings.iter().all(Reading::missing));
    assert!(!s.alert);
    assert_eq!(s.events.len(), 2);
    assert_eq!(s.events[1].kind, "gap");
}

#[test]
fn local_worker_delivers_a_complete_single_sample_to_the_ui() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let config = Config {
        port: listener.local_addr().unwrap().port(),
        ..local(0)
    };
    let svc = Service::default();
    let (notify, done) = mpsc::channel();
    svc.start(
        config,
        None,
        move || notify.send(()).unwrap(),
        |c, active| measure(c, active, |_, _, _| unreachable!()),
    )
    .unwrap();
    done.recv_timeout(Duration::from_secs(3)).unwrap();
    let view = serde_json::to_value(svc.view().unwrap()).unwrap();
    let current = &view["current"];
    assert_eq!(current["target"], "local");
    assert!(current["startedAt"].is_number());
    assert_eq!(current["running"], false);
    assert_eq!(current["probing"], false);
    assert_eq!(current["events"][0]["kind"], "started");
    assert!(current["readings"][0]["tcpMs"].is_number());
    assert!(current["readings"][0]["elapsedMs"].is_null());
    assert!(current["readings"][0]["error"].is_null());
}

#[test]
#[ignore = "runs a complete 30-second monitoring period against a local listener"]
fn periodic_loopback_and_prompt_stop() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = Config {
        port: listener.local_addr().unwrap().port(),
        ..local(30)
    };
    let svc = Service::default();
    let (notify, updates) = mpsc::channel();
    let started = Instant::now();
    let initial = svc
        .start(
            config,
            None,
            move || notify.send(()).unwrap(),
            |c, active| measure(c, active, |_, _, _| unreachable!()),
        )
        .unwrap();
    let id = initial.current.unwrap().id;
    updates.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(listener.accept().unwrap());
    // The worker publishes twice in each subsequent cycle, before and after sampling.
    updates.recv_timeout(Duration::from_secs(36)).unwrap();
    assert!(started.elapsed() >= Duration::from_secs(29));
    updates.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(listener.accept().unwrap());
    let stopped = svc.stop(id).unwrap().current.unwrap();
    assert!(!stopped.running && !stopped.probing);
    assert_eq!(stopped.readings.len(), 2);
    assert!(stopped
        .readings
        .iter()
        .all(|r| r.error.is_none() && r.tcp_ms.is_some()));
    assert_eq!(stopped.events.back().unwrap().kind, "stopped");
    // Dropping the worker's sender proves Stop woke the wait without waiting another period.
    assert_eq!(
        updates.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn repeated_failures_raise_just_one_incident_and_success_recovers() {
    let mut s = Session::new(1, local(30));
    let pattern = [
        Some("timeout"),
        Some("port_closed"),
        Some("missing"),
        Some("tls"),
        Some("request_failed"),
        Some("http_status"),
        Some("timeout"),
        Some("probe_unavailable"),
        None,
        None,
        Some("port_closed"),
        Some("port_closed"),
        Some("port_closed"),
    ];
    for (i, error) in pattern.into_iter().enumerate() {
        s.finish(Reading::empty(i as u64 * 30_000, error));
        assert_eq!(s.alert, matches!(i, 5..=7 | 12));
    }
    assert_eq!(
        s.events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        ["started", "gap", "failed", "gap", "recovered", "failed"]
    );
    assert_eq!(s.events[2].error, Some("http_status"));
}

#[test]
fn delayed_wakeup_limits_missing_points_and_breaks_failure_streak() {
    let mut s = Session::new(1, local(30));
    for at in [0, 30_000, 120_000, 150_000, 10_000] {
        s.finish(Reading::empty(at, Some("port_closed")));
    }
    assert_eq!(s.readings.iter().filter(|r| r.missing()).count(), 2);
    assert_eq!(s.failures, 1);
    assert!(!s.alert);
    s.finish(Reading::empty(9_000_000_000, None));
    assert_eq!(s.readings.len(), MAX_READINGS);
    assert_eq!(
        s.readings.iter().filter(|r| r.missing()).count(),
        MAX_READINGS - 1
    );
    for index in 1..=500 {
        s.finish(Reading::empty(
            9_000_000_000 + index * 30_000,
            (index % 4 != 0).then_some("tls"),
        ));
    }
    assert_eq!(s.events.len(), MAX_EVENTS);
    assert_eq!(s.readings.len(), MAX_READINGS);
}

#[test]
fn freshness_boundary_also_applies_to_single_checks() {
    for (end, missing) in [(99, true), (100, false), (30_099, false), (30_100, true)] {
        let mut s = Session::new(1, local(0));
        let reading = Reading::empty(100, Some("port_timeout")).at_completion(end);
        s.finish(reading);
        assert!(!s.running && !s.probing);
        assert_eq!(s.readings[0].missing(), missing);
        assert_eq!(s.readings[0].at, if missing { end } else { 100 });
    }
}

#[test]
fn suspended_probe_cannot_raise_or_clear_an_incident_after_resume() {
    use crate::journal::Failure;

    for (active_alert, rollback) in [(false, false), (true, false), (true, true)] {
        let svc = Service::default();
        let mut config = local(30);
        config.target = Target::Microsoft;
        config.archive = true;
        let mut session = Session::new(1, config);
        let started = if rollback {
            now() + 3_600_000
        } else {
            now() - 3_600_000
        };
        let attempts = if active_alert { 3 } else { 2 };
        for i in (1..=attempts).rev() {
            session.finish(Reading::empty(started - i * 30_000, Some("timeout")));
        }
        assert_eq!(session.alert, active_alert);
        svc.lock().unwrap().view.current = Some(session);
        let mut stale = Reading::empty(started, (!active_alert).then_some("timeout"));
        stale.tcp_ms = Some(1.0);
        stale.elapsed_ms = Some(3_600_000.0);
        stale.status = active_alert.then_some(200);
        let mut saved = None;
        let before = now();
        assert!(svc
            .complete(1, stale, |p| {
                saved = Some(p.clone());
                true
            })
            .unwrap());
        let archived = saved.unwrap();
        assert_eq!(archived.failure, Some(Failure::Missing));
        assert!((before..=now()).contains(&archived.at));
        assert!(archived.gap && !archived.alert && !archived.recovery);
        assert!(archived.ms.is_none() && archived.status.is_none());
        let mut current = svc.view().unwrap().current.unwrap();
        assert_eq!(current.alert, active_alert);
        assert_eq!(current.failures, 0);
        assert_eq!(current.events.iter().filter(|e| e.kind == "gap").count(), 1);
        assert!(current.readings.back().unwrap().tcp_ms.is_none());
        let mut next = Reading::empty(archived.at + 30_000, None);
        next.elapsed_ms = Some(20.0);
        let fresh = current.accept(next).unwrap();
        assert_eq!(fresh.recovery, active_alert);
        assert!(!fresh.gap && !fresh.alert);
    }
}

#[test]
fn stop_discards_inflight_sample_prevents_overlap_and_wakes_worker() {
    let svc = Service::default();
    let (started, wait) = mpsc::channel();
    let (release, finish) = mpsc::channel();
    let (notify, done) = mpsc::channel();
    let view = svc
        .start(
            local(30),
            None,
            move || notify.send(()).unwrap(),
            move |_, _| {
                started.send(()).unwrap();
                finish.recv_timeout(Duration::from_secs(3)).unwrap();
                Reading::empty(now(), Some("timeout"))
            },
        )
        .unwrap();
    let id = view.current.unwrap().id;
    wait.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(svc.clear(id), Err("quality_busy")));
    assert!(matches!(svc.stop(id + 1), Err("quality_changed")));
    let stopped = svc.stop(id).unwrap().current.unwrap();
    assert!(!stopped.running && stopped.probing);
    assert!(matches!(
        svc.start(local(0), Some(id), || {}, |_, _| unreachable!()),
        Err("quality_busy")
    ));
    release.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(3)).unwrap();
    let view = svc.view().unwrap();
    let session = view.current.unwrap();
    assert!(!session.probing && session.readings.is_empty());
    assert_eq!(session.events.len(), 2);
    assert!(matches!(svc.clear(id + 1), Err("quality_changed")));
    assert!(svc.clear(id).unwrap().current.is_none());
    assert!(matches!(
        svc.start(local(30), Some(id), || {}, |_, _| unreachable!()),
        Err("quality_changed")
    ));
}

#[test]
fn single_check_finishes_without_a_timer_and_old_stop_cannot_affect_new_run() {
    let svc = Service::default();
    let (notify, done) = mpsc::channel();
    let start = |previous, interval| {
        let signal = notify.clone();
        svc.start(
            local(interval),
            previous,
            move || signal.send(()).unwrap(),
            |_, _| Reading::empty(now(), None),
        )
        .unwrap()
        .current
        .unwrap()
        .id
    };
    let id = start(None, 0);
    done.recv_timeout(Duration::from_secs(3)).unwrap();
    let before = svc.view().unwrap();
    assert!(!before.running());
    assert_eq!(before.current.unwrap().readings.len(), 1);
    let next = start(Some(id), 300);
    done.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(svc.stop(id), Err("quality_changed")));
    assert!(svc.view().unwrap().running());
    svc.shutdown();
    assert!(!svc.view().unwrap().running());
    assert!(matches!(svc.clear(next), Err("quality_busy")));
}
