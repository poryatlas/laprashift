//! Only a verified local Verge pipe can supply traffic samples. Keep the raw
//! response and all connection identifiers out of IPC and persistent storage.
mod config;
mod history;
mod http;
mod payload;
mod pipe;

use std::collections::{BTreeMap, HashSet};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, &'static str>;
type Clients = HashSet<(bool, u16)>;
pub(super) type Delays = BTreeMap<String, Vec<(u64, u32)>>;
const CONFIG: &str = "traffic_config";
const PIPE: &str = "traffic_pipe";
const OWNER: &str = "traffic_owner";
const IDENTITY: &str = "traffic_identity";
const TIMEOUT: &str = "traffic_timeout";
const PAYLOAD: &str = "traffic_payload";
const BUDGET: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy)]
pub(super) struct Identity {
    pub(super) process: u64,
    pub(super) listener: Option<u64>,
}

impl Identity {
    pub(super) fn new(process: u64) -> Self {
        Self {
            process,
            listener: None,
        }
    }

    // Only the current request's observations can authorize a history read.
    // A bare PID is rejected by delays() and by the pipe before writing.
    pub(super) fn history_key(self) -> u64 {
        self.listener.unwrap_or(self.process)
    }
}

pub(super) struct Frame {
    pub(super) identity: Identity,
    pub(super) up: u64,
    pub(super) down: u64,
    pub(super) flows: Vec<Flow>,
}

pub(super) struct Flow {
    pub(super) id: String,
    pub(super) start: u64,
    pub(super) client: u16,
    pub(super) v6: bool,
    pub(super) node: String,
    pub(super) up: u64,
    pub(super) down: u64,
}

pub(super) fn safe_node(label: &str) -> String {
    payload::safe_node(label)
}

pub(super) fn read(port: u16) -> Result<Frame> {
    static GATE: Mutex<()> = Mutex::new(());
    bounded(&GATE, port, move |name, deadline| {
        let response = pipe::fetch(name, port, pipe::Request::Connections, deadline)?;
        payload::decode(&response.body, port, response.identity, &response.clients)
    })
}

pub(super) fn delays(port: u16, server: u64, at: u64, nodes: &[String]) -> Result<Delays> {
    // Keep the optional request independent of connection polling. Even a
    // stalled read or cancellation must not take the connections gate.
    static GATE: Mutex<()> = Mutex::new(());
    let wanted: HashSet<_> = nodes
        .iter()
        .filter(|n| history::eligible(n))
        .cloned()
        .collect();
    if wanted.is_empty() {
        return Ok(Delays::new());
    }
    if !pipe::verified(server) {
        return Err(IDENTITY);
    }
    bounded(&GATE, port, move |name, deadline| {
        let response = pipe::fetch(name, port, pipe::Request::Proxies(server), deadline)?;
        history::decode(&response.body, at, wanted)
    })
}

fn bounded<T: Send + 'static>(
    gate: &'static Mutex<()>,
    port: u16,
    action: impl FnOnce(&str, Instant) -> Result<T> + Send + 'static,
) -> Result<T> {
    if port == 0 {
        return Err(OWNER);
    }
    // Bound even synchronous shell, filesystem and IP Helper calls. A timed-out
    // worker retains the gate until cancellation and cleanup are complete.
    let deadline = Instant::now() + BUDGET;
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            let result = gate.try_lock().map_err(|_| TIMEOUT).and_then(|_guard| {
                let name = config::configured()?;
                action(&name, deadline)
            });
            let _ = send.send(result);
        })
        .map_err(|_| PIPE)?;
    recv.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => TIMEOUT,
            mpsc::RecvTimeoutError::Disconnected => PIPE,
        })?
}

#[test]
#[ignore = "requires a running local Clash Verge Rev core listening on 10808"]
fn live_verge_read_only() {
    let frame = read(10808).expect("local traffic sample");
    let direct = frame.flows.iter().filter(|f| f.node == "DIRECT").count();
    let named = frame.flows.iter().filter(|f| !f.node.is_empty()).count();
    println!("flows={} DIRECT={direct} named={named}", frame.flows.len());
}

#[test]
fn skips_optional_reads_without_a_candidate_or_verified_process() {
    // A zero port also prevents any filesystem or pipe access on regression.
    let excluded = ["", "DIRECT", "未知节点", " E", "host.invalid"].map(String::from);
    assert_eq!(delays(0, 17, 1, &excluded), Ok(Delays::new()));
    assert_eq!(delays(0, 17, 1, &["East".into()]), Err(IDENTITY));
}

#[test]
#[ignore = "requires a running local Clash Verge Rev core listening on 10808"]
fn live_verge_delays() {
    let frame = read(10808).expect("local traffic sample");
    let nodes: HashSet<_> = frame
        .flows
        .into_iter()
        .map(|f| f.node)
        .filter(|node| history::eligible(node))
        .collect();
    let server = frame.identity.history_key();
    let verified = pipe::verified(server);
    println!("verified={verified} nodes={}", nodes.len());
    let nodes: Vec<_> = nodes.into_iter().collect();
    let values = delays(10808, server, super::now(), &nodes);
    if !verified && !nodes.is_empty() {
        assert!(matches!(values, Err(IDENTITY)));
    } else {
        println!("delays={}", values.expect("local history sample").len());
    }
}
