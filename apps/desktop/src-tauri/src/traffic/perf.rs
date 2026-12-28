//! Real worker, meter, diagnostics and SQLite commits. Only the input frames
//! are synthetic. Never resolve a user application, proxy or pipe.
use super::*;
use crate::windows_snapshot::Sample;
use source::{Flow, Frame};

const PORT: u16 = 10808;
const INTERVAL: u16 = 5;
const FLOWS: u16 = 64;

fn sample(meter: &mut Meter, key: &str, start: u64) -> (Bucket, Option<&'static str>) {
    let at = now();
    let bytes = at.saturating_sub(start) * 16;
    let mut observations = Observations::default();
    observations.samples.insert(
        key.to_owned(),
        Sample {
            at,
            processes: 1,
            working_set: Some(64_000_000),
            cpu_ticks: Some((bytes * 10).to_string()),
            logical_cpus: 8,
            identity: "fixture".into(),
            tcp_connections: Some(FLOWS.into()),
            ports: vec![PORT],
            port_counts: vec![(PORT, FLOWS.into())],
        },
    );
    let flows = (0..FLOWS)
        .map(|i| {
            let client = 31000 + i;
            observations.bind((false, client), key);
            Flow {
                id: i.to_string(),
                start,
                client,
                v6: false,
                node: format!("Node {}", i % 4),
                up: bytes,
                down: bytes * 2,
            }
        })
        .collect();
    let frame = Frame {
        server: 1,
        up: bytes * u64::from(FLOWS),
        down: bytes * u64::from(FLOWS) * 2,
        flows,
    };
    let mut bucket = meter.tick(
        at,
        PORT,
        u64::from(INTERVAL) * 1000,
        Some(frame),
        observations,
    );
    meter.1.fill(&mut bucket, Some(1), |_, nodes| {
        Ok(nodes
            .iter()
            .map(|node| (node.clone(), vec![(at, 30)]))
            .collect())
    });
    (bucket, None)
}

pub fn perf_traffic(app: &AppHandle) -> impl FnOnce() -> u64 {
    let service = app.state::<Service>().inner().clone();
    let directory = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").unwrap();
    let path = std::path::PathBuf::from(directory).join("perf.sqlite3");
    std::fs::File::create_new(&path).expect("expected an isolated test directory");
    *service.history().unwrap() = Store::new(Some(path));
    let key = "a".repeat(64);
    let config = Config {
        port: PORT,
        interval: INTERVAL,
        keys: vec![key.clone()],
        limit: 500,
    };
    let app = app.clone();
    let start = now();
    let initial = service
        .start(
            config,
            0,
            move || publish(&app),
            move |meter| sample(meter, &key, start),
        )
        .unwrap();
    move || {
        let view = service.view().unwrap();
        assert!(view.running && view.error.is_none() && !view.routes.is_empty());
        service.stop(initial.id).unwrap();
        view.revision - initial.revision
    }
}
