//! Paired, opt-in resource check. Both cases have two top-level pages and use
//! only local, non-forwarding HTTP proxies. No remote debugging endpoint.
use super::switch::{manual, reply, Browser, Site};
use super::*;
use crate::chrome_env::Entry;
use std::collections::BTreeSet;
use std::net::TcpStream;
use std::os::windows::fs::MetadataExt;
use std::thread::sleep;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const URLS: [&str; 2] = ["http://a.test/fixture/a", "http://b.test/fixture/b"];
const JS: &str = "text/javascript";
const FLAGS: &[&str] = &[
    "--disable-popup-blocking",
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
];

// Each dynamically requested script delays window.load (and --dump-dom) until
// the harness releases the current phase. Keep an established proxy connection
// for attribution. No polling, animation or timer runs during the idle phase.
fn page(open_second: bool) -> String {
    let open = if open_second {
        format!("window.open('{}', '_blank', 'noopener');", URLS[1])
    } else {
        String::new()
    };
    format!(
        r#"<link rel=icon href=data:,><body><output></output><script>
        function gate(name) {{
            const s = document.createElement('script');
            s.src = location.pathname + '/' + name;
            document.body.append(s);
        }}
        {open}
        gate('idle');
        </script></body>"#
    )
}

const START: &str = r#"
    const values = new Uint32Array(262144);
    let ticks = 0;
    function work() {
        ticks++;
        for (let i = 0; i < values.length; i++)
            values[i] = Math.imul(values[i] + i, 1664525) + 1013904223;
        document.querySelector('output').textContent = values[ticks % values.length];
    }
    work();
    const timer = setInterval(work, 50);
    gate('active');
"#;
const STOP: &str = "clearInterval(timer); gate('done/' + ticks);";

// Requests can arrive in either order, including both on the same proxy.
fn scripts(sites: &[Site], phase: &str) -> [(TcpStream, u32); 2] {
    let mut pending = [None, None];
    let deadline = Instant::now() + Duration::from_secs(15);
    while pending.iter().any(Option::is_none) {
        assert!(Instant::now() < deadline, "missing {phase} script");
        for (index, site) in sites.iter().enumerate() {
            let Some((url, stream)) = site.receive() else {
                continue;
            };
            let (slot, suffix) = URLS
                .iter()
                .enumerate()
                .find_map(|(slot, base)| url.strip_prefix(*base).map(|tail| (slot, tail)))
                .expect("unexpected fixture URL");
            assert_eq!(index, slot % sites.len(), "wrong proxy");
            if phase == "idle" && suffix.is_empty() {
                reply(stream, "text/html", &page(sites.len() == 1 && slot == 0));
                continue;
            }
            let ticks = if phase == "done" {
                suffix.strip_prefix("/done/").unwrap().parse().unwrap()
            } else {
                assert_eq!(suffix, format!("/{phase}"));
                0
            };
            assert!(pending[slot].replace((stream, ticks)).is_none());
        }
        sleep(Duration::from_millis(5));
    }
    pending.map(Option::unwrap)
}

struct Reading {
    cpu: f64,
    bytes: u64,
    processes: usize,
}

fn sample(browsers: &mut [Browser], entries: &[Entry]) -> Result<Option<Reading>> {
    let mut pids = BTreeSet::new();
    let mut cpu = Some(0.0);
    let mut bytes = 0;
    for (browser, entry) in browsers.iter_mut().zip(entries) {
        let running = &mut browser.running;
        running.verify(&browser.profile)?;
        let group = Group::capture(running.child.id(), &running.path)?;
        assert!(group.members.len() > 1);
        assert!(group.members.keys().all(|pid| pids.insert(*pid)));
        assert_eq!(running.port, entry.choice.port);
        for peer in entries {
            assert_eq!(
                group.observed(peer.choice.port.unwrap()),
                Some(peer.id == entry.id),
                "proxy connection attribution failed"
            );
        }
        let mut view = entry.view(false);
        group.resources(&mut running.baseline, &mut view);
        group.check()?;
        running.verify(&browser.profile)?;
        bytes += view.private_working_set.filter(|n| *n > 0).ok_or(CHANGED)?;
        cpu = cpu.zip(view.cpu_percent).map(|(sum, value)| sum + value);
    }
    Ok(cpu.map(|cpu| Reading {
        cpu,
        bytes,
        processes: pids.len(),
    }))
}

fn measure(browsers: &mut [Browser], entries: &[Entry], phase: &str) {
    // Exclude launch and phase transitions. Discard the entire pair if a
    // process changes or if a counter cannot be read, never impute zero.
    let reset = |browsers: &mut [Browser]| {
        for browser in browsers {
            browser.running.baseline = None;
        }
    };
    reset(browsers);
    let mut readings = Vec::new();
    let start = Instant::now();
    for _ in 0..=12 {
        match sample(browsers, entries) {
            Ok(Some(reading)) => readings.push(reading),
            Ok(None) => {}
            Err(_) => reset(browsers),
        }
        if readings.len() == 7 {
            break;
        }
        sleep(Duration::from_secs(1));
    }
    assert_eq!(readings.len(), 7, "insufficient valid {phase} samples");
    readings.sort_by_key(|r| r.bytes);
    let cpu = readings.iter().map(|r| r.cpu).sum::<f64>() / readings.len() as f64;
    let counts = || readings.iter().map(|r| r.processes);
    println!(
        "cft_cost profiles={} pages=2 phase={phase} samples={} elapsed_ms={} \
         machine_cpu_mean_pct={cpu:.4} private_ws_median_bytes={} private_ws_peak_bytes={} \
         processes_min={} processes_max={}",
        browsers.len(),
        readings.len(),
        start.elapsed().as_millis(),
        readings[readings.len() / 2].bytes,
        readings.last().unwrap().bytes,
        counts().min().unwrap(),
        counts().max().unwrap()
    );
}

// Count logical file lengths only in the new profile directories. Never
// follow a junction or include the harness output and repository manifest.
fn size(path: &Path) -> u64 {
    let mut bytes = 0;
    for item in fs::read_dir(path).unwrap() {
        let item = item.unwrap();
        let info = item.metadata().unwrap();
        assert_eq!(info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT, 0);
        if info.is_dir() {
            bytes += size(&item.path());
        } else {
            bytes += info.len();
        }
    }
    bytes
}

fn run(executable: &Path, count: usize) {
    let scratch = Scratch::new();
    let mut repo = Repository::open(&scratch.path).unwrap();
    let sites: Vec<_> = (0..count).map(|_| Site::new()).collect();
    for (index, site) in sites.iter().enumerate() {
        repo.save(None, format!("test{index}"), manual(Some(site.port())))
            .unwrap();
    }
    let entries = repo.entries();
    let disk = || {
        entries
            .iter()
            .map(|entry| size(&repo.profile(entry).unwrap().path))
            .sum::<u64>()
    };
    let before = disk();
    let start = Instant::now();
    let mut browsers: Vec<_> = entries
        .iter()
        .zip(URLS)
        .map(|(entry, url)| Browser::visit_with_flags(executable, &repo, entry, url, None, FLAGS))
        .collect();
    let idle = scripts(&sites, "idle");
    let cold_ms = start.elapsed().as_millis();
    sleep(Duration::from_secs(3));
    measure(&mut browsers, entries, "idle");
    for (stream, _) in idle {
        reply(stream, JS, START);
    }
    let active = scripts(&sites, "active");
    measure(&mut browsers, entries, "active");
    for (stream, _) in active {
        reply(stream, JS, STOP);
    }
    let [(first, ticks_a), (second, ticks_b)] = scripts(&sites, "done");
    assert!(ticks_a > 1 && ticks_b > 1, "missing page activity");
    let groups: Vec<_> = browsers
        .iter()
        .map(|b| Group::capture(b.running.child.id(), executable).unwrap())
        .collect();
    let done = "document.body.textContent = 'measured';";
    reply(
        second,
        JS,
        if count == 1 { "window.close();" } else { done },
    );
    reply(first, JS, done);
    for (browser, group) in browsers.iter_mut().zip(groups) {
        assert!(browser.finish(|| {}).contains("<body>measured</body>"));
        group.wait().unwrap();
    }
    let delta = disk().checked_sub(before).unwrap();
    println!(
        "cft_cost profiles={count} pages=2 cold_ms={cold_ms} \
         ticks_a={ticks_a} ticks_b={ticks_b} profile_delta_bytes={delta}"
    );
}

pub(super) fn compare(executable: &Path) {
    run(executable, 1);
    run(executable, 2);
}
