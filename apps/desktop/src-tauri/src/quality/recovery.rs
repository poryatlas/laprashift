//! Opt-in native test. Disconnect only our own ephemeral loopback listener.
//! The real worker, 30-second cadence, UI notifications and SQLite stay active.
use super::*;
use crate::journal::Failure;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;

pub fn perf_recovery(app: &AppHandle, observe: impl Fn(usize)) {
    let read = app.state::<Journal>().perf_probes();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = Config {
        archive: true,
        target: Target::Local,
        port: addr.port(),
        interval: 30,
    };
    let service = app.state::<Service>().inner().clone();
    let (tx, rx) = mpsc::channel();
    let handle = app.clone();
    let initial = service
        .start(
            config,
            None,
            move || {
                publish(&handle);
                let state = handle.state::<Service>().view().unwrap();
                if let Some(session) = state.current.filter(|s| !s.probing) {
                    let _ = tx.send(session);
                }
            },
            |config, active| measure(config, active, |_, _, _| unreachable!()),
        )
        .unwrap();
    let mut endpoint = Some(listener);
    let mut timestamps = Vec::new();
    for index in 0..6 {
        let state = rx.recv_timeout(Duration::from_secs(40)).unwrap();
        assert!(state.running && !state.archive_error && state.recent.is_empty());
        assert_eq!(state.readings.len(), index + 1);
        let last = state.readings.back().unwrap();
        timestamps.push(last.at);
        assert_eq!(state.alert, index == 3);
        if let Some(server) = &endpoint {
            assert_eq!(last.error, None);
            drop(server.accept().expect("missing local connection"));
        } else {
            assert!(matches!(last.error, Some("port_closed" | "port_timeout")));
        }
        match index {
            0 => drop(endpoint.take()),
            3 => {
                let server = TcpListener::bind(addr).expect("test port no longer available");
                server.set_nonblocking(true).unwrap();
                endpoint = Some(server);
            }
            _ => {}
        }
        println!(
            "Probe {}: {:?}, alert={}",
            index + 1,
            last.error,
            state.alert
        );
        observe(index + 1);
    }
    let state = service
        .stop(initial.current.unwrap().id)
        .unwrap()
        .current
        .unwrap();
    assert!(!state.probing && !state.running);
    assert_eq!(
        state.events.iter().map(|e| e.kind).collect::<Vec<_>>(),
        ["started", "failed", "recovered", "stopped"]
    );
    let points = read();
    assert_eq!(points.len(), 6);
    for (index, point) in points.iter().enumerate() {
        assert_eq!(point.at, timestamps[index]);
        assert_eq!(point.port, addr.port());
        assert_eq!(point.target, Target::Local);
        assert!(!point.gap);
        assert_eq!(point.first, index == 0);
        assert_eq!(point.alert, index == 3);
        assert_eq!(point.recovery, index == 4);
        if (1..=3).contains(&index) {
            assert!(matches!(
                point.failure,
                Some(Failure::Closed | Failure::LocalTimeout)
            ));
        } else {
            assert!(point.failure.is_none() && point.ms.is_some());
        }
    }
    assert!(timestamps
        .windows(2)
        .all(|pair| (29_000..40_000).contains(&(pair[1] - pair[0]))));
}
