use super::*;
use crate::traffic::diagnostics::Kind;
use std::cell::Cell;

fn recorder() -> Service {
    let service = Service::new(Store::memory());
    {
        let mut s = service.lock().unwrap();
        s.view.running = true;
        s.view.interval = 5;
        s.view.apps = 1;
        s.tracker = Tracker::new(vec![app()], 500);
    }
    service
}

#[test]
fn pre_sleep_response_cannot_seed_post_wake_rates_or_remove_a_watch() {
    let service = recorder();
    let mut m = Meter::default();
    let mut draft = None;
    for i in 0..2 {
        let at = START + i * 5000;
        service
            .collect_sample(
                &mut m,
                &mut draft,
                |m| (tick(m, i, Some(data(i))), None),
                || at,
            )
            .unwrap();
    }
    assert!(service.view().unwrap().core_rate.is_some());
    service
        .watch(0, app(), Some("日本 01".into()), false)
        .unwrap();

    // Both the pipe response and CPU counters were captured before sleep
    // but their timestamps were assigned after waking.
    let clock = Cell::new(START + 10_000);
    let wake = START + 130_000;
    service
        .collect_sample(
            &mut m,
            &mut draft,
            |m| {
                let mut stale = obs(clock.get());
                stale.samples.get_mut(&app()).unwrap().at = wake;
                clock.set(wake);
                let mut row = m.tick(wake, PORT, 5000, Some(data(2)), stale);
                row.registered = Some(Default::default());
                m.1.fill(&mut row, Some(19), |_, _| {
                    Ok([("日本 01".into(), vec![(wake, 800)])].into())
                });
                (row, None)
            },
            || clock.get(),
        )
        .unwrap();
    let view = service.view().unwrap();
    assert_eq!((view.at, view.elapsed), (START + 5000, 0));
    assert!(view.partial && view.core_rate.is_none() && view.routes.is_empty());
    assert!(view.health.rules.contains_key(&app()));
    assert_eq!(view.health.apps, [app()]);
    assert_eq!(
        service
            .history()
            .unwrap()
            .read(wake, query())
            .unwrap()
            .count,
        2
    );

    for i in 0..2 {
        let at = wake + (i + 1) * 5000;
        service
            .collect_sample(
                &mut m,
                &mut draft,
                |m| {
                    let mut row = m.tick(at, PORT, 5000, Some(data(1000 + i)), obs(at));
                    m.1.fill(&mut row, Some(19), |_, _| panic!("extra delay read"));
                    assert!(row.diagnostics.details.iter().all(|d| d.latency.is_none()));
                    assert_eq!(row.apps[&app()].cpu_count, i as u32);
                    assert_eq!(row.apps[&app()].cpu, 5.0 * i as f64);
                    assert_eq!(row.core.up, 100 * i);
                    assert_eq!(row.routes.iter().map(|r| r.bytes.up).sum::<u64>(), 60 * i);
                    (row, None)
                },
                || at,
            )
            .unwrap();
        assert_eq!(service.view().unwrap().core_rate.is_some(), i == 1);
    }
    let history = service
        .history()
        .unwrap()
        .read(wake + 10_000, query())
        .unwrap();
    assert_eq!((history.count, history.valid), (4, 2));
    assert_eq!(history.core.unwrap().up, 200);
    assert!(history.event_kinds.contains(&Kind::Gap));
    assert!(history.event_kinds.contains(&Kind::Watch));
}

#[test]
fn latency_budget_starts_at_lookup_even_if_the_frame_predates_sleep() {
    let mut meter = Meter::default();
    let wake = Instant::now();
    let mut stale = tick(&mut meter, 0, Some(data(0)));
    let mut reads = 0;
    meter.1.fill_at(&mut stale, Some(19), wake, |_, _| {
        reads += 1;
        Ok(Default::default())
    });
    assert!(!meter.finish(START, START + 120_000, 0, 5000));
    assert_eq!(reads, 1);
    // A normal tick, wall-clock rollback, then the exact monotonic deadline.
    for (frame, seconds, expected) in [(25, 5, 1), (1, 10, 1), (11, 59, 1), (12, 60, 2)] {
        let mut b = tick(&mut meter, frame, Some(data(frame)));
        let now = wake + Duration::from_secs(seconds);
        meter.1.fill_at(&mut b, Some(19), now, |_, _| {
            reads += 1;
            Ok(Default::default())
        });
        assert_eq!(reads, expected);
    }
}

#[test]
fn discarded_errors_and_successes_do_not_report_source_changes() {
    let service = recorder();
    let mut m = Meter::default();
    let mut draft = None;
    for (start, at, end, n, lost) in [
        (0, 0, 0, None, false),
        (5, 5, 5, None, false),
        (10, 6, 6, None, false), // rollback while reading the pipe
        (11, 11, 11, None, false),
        (16, 16, 16, None, false),
        (21, 21, 21, None, true),
        (26, 26, 36, Some(1), true), // suspended during a later lookup
        (41, 41, 41, Some(900), false),
        (46, 46, 46, Some(901), false),
    ] {
        let clock = Cell::new(START + start * 1000);
        let at = START + at * 1000;
        service
            .collect_sample(
                &mut m,
                &mut draft,
                |m| {
                    let row = m.tick(at, PORT, 5000, n.map(data), obs(at));
                    clock.set(START + end * 1000);
                    (row, n.is_none().then_some("traffic_pipe"))
                },
                || clock.get(),
            )
            .unwrap();
        let view = service.view().unwrap();
        assert_eq!(
            view.health
                .alerts
                .iter()
                .any(|e| e.kind == Kind::SourceLost),
            lost
        );
        assert_eq!(view.error.is_some(), start < 41);
    }
    let history = service
        .history()
        .unwrap()
        .read(START + 46_000, query())
        .unwrap();
    assert_eq!((history.count, history.valid), (7, 1));
    assert_eq!(history.core.unwrap().up, 100);
    for (kind, at) in [(Kind::SourceLost, 21), (Kind::SourceRestored, 41)] {
        let mut events = history.events.iter().filter(|e| e.kind == kind);
        assert_eq!(events.next().unwrap().at, START + at * 1000);
        assert!(events.next().is_none());
    }
}

#[test]
fn sample_window_includes_process_timestamps_and_uses_the_configured_period() {
    for period in [5000, 10_000, 30_000] {
        let end = START + 2 * period;
        for (at, process, finish, elapsed, ok) in [
            (START, START, end - 1, 0, true),
            (START, START, end, 0, false),
            (START, START, START, 2 * period, false),
            (START - 1, START, START, 0, false),
            (START, START - 1, START, 0, false),
            (START, START + 1, START, 0, false),
        ] {
            let mut m = Meter::default();
            m.tick(at, PORT, period, Some(data(1)), obs(process));
            assert_eq!(m.finish(START, finish, elapsed, period), ok);
        }
    }
}
