//! Read-only aggregate. Only inspect Chrome candidates and never pass individual
//! process records, paths or identifiers to the webview.
pub(crate) mod history;
use crate::windows_snapshot::{inspect, visit_processes};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::Threading::{GetActiveProcessorCount, ALL_PROCESSOR_GROUPS};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Sample {
    at: u64,
    processes: usize,
    unverified: usize,
    private_working_set: Option<u64>,
    cpu_ticks: Option<String>,
    logical_cpus: u32,
    identity: String,
    session: String,
}

struct Process {
    started: u64,
    cpu_ticks: Option<u64>,
    private_working_set: Option<u64>,
}

fn chrome_image(path: &Path) -> bool {
    let mut parts = path.iter().rev().map(|part| part.to_ascii_lowercase());
    path.is_absolute()
        && parts.next().is_some_and(|name| name == "chrome.exe")
        && parts.next().is_some_and(|dir| dir == "application")
        && parts.next().is_some_and(|dir| {
            matches!(
                dir.to_str(),
                Some("chrome" | "chrome beta" | "chrome dev" | "chrome sxs")
            )
        })
        && parts.next().is_some_and(|dir| dir == "google")
}

pub(crate) fn private_working_set(handle: &OwnedHandle) -> Option<u64> {
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    // Older Windows versions may only fill the prefix of EX2. Never interpret
    // a missing field as zero, or substitute committed bytes or shared pages.
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size,
        PrivateWorkingSetSize: usize::MAX,
        ..Default::default()
    };
    // EX2 has the same C prefix as PROCESS_MEMORY_COUNTERS. The handle remains
    // open throughout this call and belongs to the image we just inspected.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            handle.as_raw_handle(),
            std::ptr::from_mut(&mut counters).cast(),
            size,
        )
    };
    (ok != 0 && counters.cb == size && counters.PrivateWorkingSetSize != usize::MAX)
        .then_some(counters.PrivateWorkingSetSize as u64)
}

fn read_process(pid: u32) -> Option<Process> {
    let owner = inspect(pid).ok()?;
    if !chrome_image(&owner.path) {
        return None;
    }
    Some(Process {
        started: owner.instance.started.parse().ok()?,
        cpu_ticks: owner.cpu_ticks,
        private_working_set: private_working_set(&owner.handle),
    })
}

fn token(value: impl Hash) -> String {
    let mut hash = DefaultHasher::new();
    value.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

#[derive(Default)]
struct Snapshot(BTreeMap<u32, Option<Process>>);

impl Snapshot {
    fn visit(&mut self, name: &[u16], pid: u32, read: impl FnOnce(u32) -> Option<Process>) {
        if name.len() == "chrome.exe".len()
            && String::from_utf16_lossy(name).eq_ignore_ascii_case("chrome.exe")
        {
            self.0.entry(pid).or_insert_with(|| read(pid));
        }
    }

    fn finish(self, at: u64, logical_cpus: u32) -> Sample {
        let mut owners = Vec::new();
        let mut cpu = Some(0u64);
        let mut memory = Some(0u64);
        let mut unverified = 0;
        for (pid, process) in self.0 {
            let Some(process) = process else {
                unverified += 1;
                continue;
            };
            owners.push((process.started, pid));
            cpu = cpu.and_then(|sum| sum.checked_add(process.cpu_ticks?));
            memory = memory.and_then(|sum| sum.checked_add(process.private_working_set?));
        }
        // CPU deltas require identical process membership. For memory, keep the
        // baseline across renderer churn but break it when the oldest owner exits.
        let session = owners.iter().min().map(token).unwrap_or_default();
        let processes = owners.len();
        Sample {
            at,
            processes,
            unverified,
            private_working_set: memory.filter(|_| processes > 0),
            cpu_ticks: cpu
                .filter(|_| processes > 0 && logical_cpus > 0)
                .map(|ticks| ticks.to_string()),
            logical_cpus,
            identity: token(owners),
            session,
        }
    }
}

// The minute recorder uses the same snapshot as the five-second live panel.
// Never archive counters gathered on both sides of a suspension as one point.
fn sample_finished(
    start: SystemTime,
    end: SystemTime,
    elapsed: Duration,
) -> Result<u64, &'static str> {
    let wall = end.duration_since(start).map_err(|_| "check_failed")?;
    if wall.max(elapsed) >= Duration::from_secs(10) {
        return Err("check_failed");
    }
    Ok(end
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "check_failed")?
        .as_millis() as u64)
}

fn sample(visible: impl Fn() -> bool) -> Result<Sample, &'static str> {
    if !visible() {
        return Err("hidden");
    }
    let start = SystemTime::now();
    let timer = Instant::now();
    let mut snapshot = Snapshot::default();
    visit_processes(|name, pid| {
        snapshot.visit(name, pid, read_process);
        Ok(())
    })?;
    if !visible() {
        return Err("hidden");
    }
    let at = sample_finished(start, SystemTime::now(), timer.elapsed())?;
    Ok(snapshot.finish(at, unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }))
}

#[tauri::command]
pub(crate) async fn chrome_memory(window: tauri::WebviewWindow) -> Result<Sample, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        sample(|| window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true))
    })
    .await
    .map_err(|_| "check_failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suspended_scan_cannot_feed_the_minute_recorder() {
        let start = UNIX_EPOCH + Duration::from_secs(100);
        assert_eq!(
            sample_finished(start, start + Duration::from_millis(9999), Duration::ZERO),
            Ok(109999)
        );
        assert!(sample_finished(start, start + Duration::from_secs(10), Duration::ZERO).is_err());
        assert!(sample_finished(start, start - Duration::from_millis(1), Duration::ZERO).is_err());
        assert!(sample_finished(
            start,
            start + Duration::from_secs(7),
            Duration::from_secs(12)
        )
        .is_err());
    }

    #[test]
    fn a_hidden_window_cannot_start_a_sample() {
        assert_eq!(sample(|| false).err(), Some("hidden"));
    }

    #[test]
    #[ignore = "Requires Windows with PROCESS_MEMORY_COUNTERS_EX2 support"]
    fn samples_only_the_test_process_with_production_permissions() {
        let process = inspect(std::process::id()).unwrap();
        assert!(private_working_set(&process.handle).is_some_and(|bytes| bytes > 0));
    }

    #[test]
    #[ignore = "Requires a running standard Chrome installation and Windows EX2 counters"]
    fn samples_running_chrome() -> Result<(), &'static str> {
        let start = Instant::now();
        let mut previous: Option<Sample> = None;
        let mut complete = 0;
        let mut stable_pairs = 0;
        let mut issue = None;
        println!(); // Keep the first record separate from the test harness prefix.
        for index in 0..7 {
            std::thread::sleep(Duration::from_secs(5 * index).saturating_sub(start.elapsed()));
            let Ok(current) = sample(|| true) else {
                issue = Some("sampling_failed");
                break;
            };
            let same_members = previous.as_ref().map(|last| {
                current.processes == last.processes && current.identity == last.identity
            });
            // Explicitly allow-list fields so neither membership token is logged.
            let row = serde_json::json!({
                "at": current.at,
                "processes": current.processes,
                "unverified": current.unverified,
                "privateWorkingSet": current.private_working_set,
                "cpuTicks": current.cpu_ticks,
                "logicalCpus": current.logical_cpus,
                "sameMembers": same_members,
            });
            println!("CHROME_MEMORY_SAMPLE {row}");
            if current.unverified > 0 {
                issue = Some("incomplete_coverage");
            } else if current.processes == 0 {
                issue = Some("no_verified_chrome");
            } else if current.private_working_set.is_none() || current.cpu_ticks.is_none() {
                issue = Some("missing_counters");
            } else {
                complete += 1;
                if same_members == Some(true) {
                    stable_pairs += 1;
                }
            }
            previous = Some(current);
        }
        if issue.is_none() && stable_pairs == 0 {
            issue = Some("no_stable_cpu_interval");
        }
        let result = serde_json::json!({
            "status": if issue.is_some() { "unavailable" } else { "ok" },
            "reason": issue,
            "complete": complete,
            "stablePairs": stable_pairs,
        });
        println!("CHROME_MEMORY_RESULT {result}");
        issue.map_or(Ok(()), Err)
    }

    fn process(started: u64) -> Option<Process> {
        Some(Process {
            started,
            cpu_ticks: Some(500),
            private_working_set: Some(1024),
        })
    }

    fn add(snapshot: &mut Snapshot, pid: u32, row: Option<Process>) {
        let name = "CHROME.EXE".encode_utf16().collect::<Vec<_>>();
        snapshot.visit(&name, pid, |_| row);
    }

    #[test]
    fn verifies_install_layout_and_filters_before_opening_an_image() {
        assert!(chrome_image(Path::new(
            r"C:\Google\Chrome\Application\chrome.exe"
        )));
        assert!(chrome_image(Path::new(
            r"C:\user\google\Chrome SxS\Application\CHROME.EXE"
        )));
        assert!(!chrome_image(Path::new(
            r"C:\Chromium\Application\chrome.exe"
        )));
        assert!(!chrome_image(Path::new(
            r"C:\Google\Chrome\Application\other.exe"
        )));
        let mut snapshot = Snapshot::default();
        snapshot.visit(
            &"other1.exe".encode_utf16().collect::<Vec<_>>(),
            42,
            |_| panic!(),
        );
        add(&mut snapshot, 1234567, process(54321));
        add(&mut snapshot, 1234567, process(54321));
        add(&mut snapshot, 2, process(11));
        add(&mut snapshot, 3, None);
        let sample = snapshot.finish(5, 4);
        assert_eq!((sample.processes, sample.unverified), (2, 1));
        assert_eq!(sample.private_working_set, Some(2048));
        assert_eq!(sample.cpu_ticks.as_deref(), Some("1000"));
        let json = serde_json::to_value(&sample).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "at": 5, "processes": 2, "unverified": 1, "privateWorkingSet": 2048,
                "cpuTicks": "1000", "logicalCpus": 4,
                "identity": sample.identity, "session": sample.session,
            })
        );
    }

    #[test]
    fn never_reports_a_partial_counter_or_absent_browser_as_zero() {
        let empty = Snapshot::default().finish(0, 4);
        assert!(empty.session.is_empty());
        assert_eq!(empty.private_working_set, None);
        assert_eq!(empty.cpu_ticks, None);
        let mut snapshot = Snapshot::default();
        add(&mut snapshot, 1, process(1));
        let mut partial = process(2).unwrap();
        partial.private_working_set = None;
        add(&mut snapshot, 2, Some(partial));
        let sample = snapshot.finish(5, 4);
        assert_eq!(sample.private_working_set, None);
        assert_eq!(sample.cpu_ticks.as_deref(), Some("1000"));
    }

    #[test]
    fn reusing_an_id_changes_the_counter_identity_and_restarting_resets_memory() {
        let sample = |start, child| {
            let mut snapshot = Snapshot::default();
            add(&mut snapshot, 7, process(start));
            add(&mut snapshot, 4, process(child));
            snapshot.finish(5, 4)
        };
        let first = sample(10, 20);
        let next = sample(10, 30);
        let restarted = sample(40, 50);
        assert_ne!(first.identity, next.identity);
        assert_eq!(first.session, next.session);
        assert_ne!(next.session, restarted.session);
    }
}
