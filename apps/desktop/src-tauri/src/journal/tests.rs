use super::*;

#[test]
fn no_implicit_storage() {
    let j = Journal::new(None);
    assert!(j.lock().unwrap().archive.read(0, now()).is_err());
}

#[test]
fn quality_rollover_labels_incomplete_reports_and_counts_archived_probes_once() {
    let at = AT + 3_600_000;
    for archive in [false, true] {
        let dir = Scratch::new();
        let j = Journal::new(Some(dir.0.clone()));
        let recent = crate::quality::tests::rollover(&j, archive, AT);
        let (mut v, probes) = j.collect(at, 24, recent).unwrap();
        v.build(24, probes, Ok(Flows::default()));
        assert_eq!(v.quality[0].success, 120);
        assert_eq!(v.report.contains("未归档样本已移出内存"), !archive);
        if archive {
            assert!(v.report.contains("本机归档 121 条 · 本次检测内存 0 条"));
            assert!(v.report.contains("120/121 次（99.2%）"));
        } else {
            assert!(v.report.contains("本机归档 0 条 · 本次检测内存 120 条"));
            assert!(v.report.contains("120/120 次（100.0%）"));
            let recent = crate::quality::tests::rollover(&j, false, AT);
            let (narrow, _) = j.collect(at, 1, recent).unwrap();
            assert!(narrow.issues.is_empty() && !narrow.truncated);
        }
        let token = j.lock().unwrap().preview(0, v.report.clone()).unwrap();
        assert_eq!(
            std::fs::read_to_string(j.export(token).unwrap()).unwrap(),
            v.report
        );
    }
}

#[test]
fn advice_includes_early_alerts_even_if_their_rows_have_been_trimmed() {
    let mut view = View::new(AT);
    view.build(
        24,
        Vec::new(),
        Ok(Flows {
            lost: true,
            resource: true,
            partial: true,
            ..Flows::default()
        }),
    );
    assert!(view.events.is_empty() && view.truncated);
    assert!(view.report.contains("内核数据曾中断"));
    assert!(view.report.contains("资源异常"));
}

#[test]
fn real_loopback_outage_and_recovery_survive_reopen_and_export() {
    let dir = Scratch::new();
    let j = Journal::new(Some(dir.0.clone()));
    crate::quality::tests::archived_loopback_recovery(&j);
    drop(j);
    let reopened = Journal::new(Some(dir.0.clone()));
    let at = now();
    let (probes, cut) = reopened
        .lock()
        .unwrap()
        .archive
        .read(at - 60_000, at)
        .unwrap();
    assert!(!cut);
    let mut v = View::new(at);
    v.build(1, probes, Ok(Flows::default()));
    let row = &v.quality[0];
    assert_eq!(
        (row.count, row.success, row.alerts, row.recoveries),
        (4, 1, 1, 1)
    );
    assert_eq!(
        v.events
            .iter()
            .filter(|e| e.level == Level::Recovery)
            .count(),
        1
    );
    let token = reopened
        .lock()
        .unwrap()
        .preview(0, v.report.clone())
        .unwrap();
    let file = reopened.export(token).unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    assert_eq!(v.report, text);
    assert!(text.contains("25.0%") && !text.contains(&row.port.to_string()));
}

#[test]
fn sparse_history_has_no_invented_success_or_latency_between_samples() {
    let mut v = View::new(AT + 59 * 60_000);
    let mut failure = point(AT + 180_000);
    failure.failure = Some(Failure::Closed);
    let mut missing = point(AT + 240_000);
    missing.failure = Some(Failure::Missing);
    missing.ms = None;
    v.build(
        1,
        vec![missing, point(AT + 1), failure, point(AT)],
        Ok(Flows::default()),
    );
    let t = &v.quality[0].trend;
    assert_eq!(t.len(), 3);
    assert_eq!((t[0].at, t[0].count, t[0].p50), (AT, 2, Some(5.0)));
    assert_eq!(
        (t[1].at, t[1].success, t[1].p95, t[1].missing),
        (AT + 180_000, 0, None, 0)
    );
    assert_eq!((t[2].at, t[2].missing, t[2].p50), (AT + 240_000, 1, None));
}

#[test]
fn full_week_preserves_quality_totals_and_limits_chart_resolution() {
    let n = 20_160;
    let mut v = View::new(AT + 7 * 86_400_000 - 1);
    let points = (0..n)
        .map(|i| {
            let mut p = point(AT + i * 30_000);
            p.first = i == 0;
            p.ms = Some((i % 500) as f64);
            p
        })
        .collect();
    v.build(168, points, Ok(Flows::default()));
    let t = &v.quality[0].trend;
    assert_eq!(t.len(), 72);
    assert_eq!(t.iter().map(|p| p.success).sum::<usize>(), n as usize);
    assert_eq!(t[71].at, AT + 71 * 140 * 60_000);
    assert_eq!(v.events.len(), 1);
}

const AT: u64 = 1_800_000_000_000;
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "lapra-journal-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn point(at: u64) -> Probe {
    Probe {
        at,
        port: 39875,
        target: Target::Local,
        ms: Some(5.0),
        status: None,
        failure: None,
        first: true,
        gap: false,
        alert: false,
        recovery: false,
    }
}

#[test]
#[ignore = "accelerated 48-hour replay, writes two temporary SQLite archives"]
fn two_days_of_monitoring_survive_reopen() {
    const HOURS: u64 = 48;
    let dir = Scratch::new();
    let journal = Journal::new(Some(dir.0.clone()));
    let start = std::time::Instant::now();
    crate::traffic::tests::replay_history(&dir.0.join("traffic-v1.sqlite3"), HOURS, |i, at| {
        assert_eq!(at, AT + i * 5000);
        if i % 6 == 0 {
            let mut probe = point(at);
            probe.first = i == 0;
            journal.record(&probe).unwrap();
        }
        if (i + 1) % 720 == 0 {
            println!(
                "replayed_hours={} elapsed_ms={}",
                (i + 1) / 720,
                start.elapsed().as_millis()
            );
        }
    });
    drop(journal);
    let reopened = Journal::new(Some(dir.0.clone()));
    let end = AT + HOURS * 3_600_000 - 1;
    let (rows, cut) = reopened.lock().unwrap().archive.read(AT, end).unwrap();
    assert!(!cut);
    assert_eq!(rows.len() as u64, HOURS * 120);
    for (i, probe) in rows.iter().enumerate() {
        assert_eq!(probe.at, AT + i as u64 * 30_000);
        assert_eq!(probe.first, i == 0);
    }
}

#[test]
fn interrupted_writes_recover_both_histories_and_clear_independently() {
    use crate::traffic::tests::recovery;
    use rusqlite::Connection;
    use std::process::Command;

    const CHILD: &str = "LAPRASHIFT_TEST_INTERRUPTED_HISTORY";
    const MIDNIGHT: u64 = (AT / 86_400_000 + 1) * 86_400_000;
    const TRAFFIC: &str = "traffic-v1.sqlite3";
    const QUALITY: &str = "quality-v1.sqlite3";
    if let Some(folder) = std::env::var_os(CHILD) {
        let root = PathBuf::from(folder);
        assert!(root.starts_with(std::env::temp_dir()));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let j = Journal::new(Some(root.clone()));
        j.record(&point(MIDNIGHT - 30_000)).unwrap();
        let mut missing = point(MIDNIGHT);
        missing.ms = None;
        missing.failure = Some(Failure::Missing);
        j.record(&missing).unwrap();
        j.record(&point(MIDNIGHT + 30_000)).unwrap();
        j.launch(None, None, Action::Start, false, "submitted", None);
        recovery::record(&root.join(TRAFFIC), MIDNIGHT);

        // Flush dirty pages, then skip destructors. Reopening must recover
        // both rollback journals, not just read a cleanly closed database.
        let quality = Connection::open(root.join(QUALITY)).unwrap();
        let traffic = Connection::open(root.join(TRAFFIC)).unwrap();
        quality.execute_batch("BEGIN; DELETE FROM probes;").unwrap();
        traffic
            .execute_batch("BEGIN; DELETE FROM minutes;")
            .unwrap();
        quality.cache_flush().unwrap();
        traffic.cache_flush().unwrap();
        std::process::exit(73);
    }

    let dir = Scratch::new();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "journal::tests::interrupted_writes_recover_both_histories_and_clear_independently",
            "--nocapture",
        ])
        .env(CHILD, &dir.0)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(73), "{output:?}");
    for file in [QUALITY, TRAFFIC] {
        assert!(dir.0.join(format!("{file}-journal")).is_file());
    }
    let j = Journal::new(Some(dir.0.clone()));
    let mut s = j.lock().unwrap();
    assert!(s.launches.is_empty());
    let (rows, cut) = s.archive.read(0, MIDNIGHT + 30_000).unwrap();
    assert!(!cut);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].failure, Some(Failure::Missing));
    let week = 7 * 86_400_000;
    let (rows, _) = s.archive.read(0, MIDNIGHT + week).unwrap();
    assert_eq!((rows.len(), rows[0].at), (2, MIDNIGHT));
    let (rows, _) = s.archive.read(0, MIDNIGHT + week + 1).unwrap();
    assert_eq!((rows.len(), rows[0].at), (1, MIDNIGHT + 30_000));
    let token = s.preview(0, "已导出报告".into()).unwrap();
    drop(s);
    let report = j.export(token).unwrap();
    j.lock().unwrap().clear(0).unwrap();
    j.record(&point(MIDNIGHT + week + 1)).unwrap();
    recovery::verify_and_clear(&dir.0.join(TRAFFIC), MIDNIGHT);
    let (rows, _) = j
        .lock()
        .unwrap()
        .archive
        .read(0, MIDNIGHT + week + 1)
        .unwrap();
    assert_eq!((rows.len(), rows[0].at), (1, MIDNIGHT + week + 1));
    assert_eq!(std::fs::read_to_string(report).unwrap(), "已导出报告");
}

#[test]
fn reading_does_not_create_a_database_and_only_archived_probes_survive_reopen() {
    let dir = Scratch::new();
    let new = || Journal::new(Some(dir.0.clone()));
    let j = new();
    assert!(j.lock().unwrap().archive.read(0, AT).unwrap().0.is_empty());
    j.launch(
        Some("sensitive".to_owned()),
        None,
        Action::Start,
        false,
        "submitted",
        None,
    );
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
    j.record(&point(AT)).unwrap();
    j.record(&point(AT + 100)).unwrap();
    drop(j);
    let j = new();
    let mut s = j.lock().unwrap();
    assert!(s.launches.is_empty());
    assert_eq!(s.archive.read(AT + 1, AT + 101).unwrap().0.len(), 1);
    assert_eq!(s.archive.read(0, AT + 604_800_001).unwrap().0.len(), 1);
    assert_eq!(s.archive.read(0, AT + 200).unwrap().0.len(), 1);
    s.clear(0).unwrap();
    assert!(s.archive.read(0, AT + 200).unwrap().0.is_empty());
}

#[test]
fn failed_quality_commit_preserves_expiring_rows_and_allows_retry() {
    let dir = Scratch::new();
    let j = Journal::new(Some(dir.0.clone()));
    j.record(&point(AT)).unwrap();
    // A competing reader permits the purge and insert, but blocks COMMIT.
    let reader = rusqlite::Connection::open(dir.0.join("quality-v1.sqlite3")).unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM probes;")
        .unwrap();
    let after_week = AT + 7 * 86_400_000 + 1;
    assert_eq!(j.record(&point(after_week)), Err(STORAGE));
    reader.execute_batch("ROLLBACK;").unwrap();
    let mut s = j.lock().unwrap();
    assert_eq!(s.revision, 1);
    assert_eq!(s.archive.read(0, AT).unwrap().0.len(), 1);
    drop(s);
    j.record(&point(after_week)).unwrap();
    drop(j);
    let reopened = Journal::new(Some(dir.0.clone()));
    let (rows, _) = reopened
        .lock()
        .unwrap()
        .archive
        .read(0, after_week)
        .unwrap();
    assert_eq!((rows.len(), rows[0].at), (1, after_week));
}

#[test]
fn invalid_or_foreign_databases_are_not_replaced() {
    let dir = Scratch::new();
    let path = dir.0.join("quality-v1.sqlite3");
    let j = Journal::new(Some(dir.0.clone()));
    let mut bad = point(AT);
    bad.port = 0;
    assert!(j.record(&bad).is_err());
    assert!(!path.exists());
    std::fs::write(&path, b"unsupported").unwrap();
    assert!(j.record(&point(AT)).is_err());
    assert!(j.lock().unwrap().clear(0).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"unsupported");
}

#[test]
fn report_is_an_exact_bounded_snapshot_and_clear_invalidates_pending_work() {
    let dir = Scratch::new();
    let j = Journal::new(Some(dir.0.clone()));
    let epoch = j.lock().unwrap().epoch;
    let token = j.lock().unwrap().preview(epoch, "脱敏文本".into()).unwrap();
    j.lock().unwrap().preview(epoch, "later".into()).unwrap();
    let file = j.export(token).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "脱敏文本");
    assert!(Path::new(&file).starts_with(dir.0.join("Reports")));
    let fixed = write_report(&dir.0, "first", AT, 1).unwrap();
    assert_eq!(write_report(&dir.0, "second", AT, 1), Err(EXPORT));
    assert_eq!(std::fs::read_to_string(fixed).unwrap(), "first");
    j.launch(
        None,
        None,
        Action::Start,
        false,
        "skipped",
        Some("already_running"),
    );
    assert_eq!(j.lock().unwrap().clear(0), Err(CHANGED));
    j.lock().unwrap().clear(1).unwrap();
    assert_eq!(j.export(token), Err(CHANGED));
    assert_eq!(
        j.lock().unwrap().preview(epoch, "stale".into()),
        Err(CHANGED)
    );
    assert!(Path::new(&file).exists());
    for _ in 0..18 {
        j.lock().unwrap().preview(epoch + 1, "x".into()).unwrap();
    }
    assert_eq!(j.lock().unwrap().previews.len(), 16);
}

#[test]
fn quality_distinguishes_tcp_and_https_success_failures_and_missing_in_redacted_output() {
    let mut probes = Vec::new();
    for i in 1..=20 {
        let mut p = point(AT + i);
        p.ms = Some(i as f64);
        p.first = i == 1;
        probes.push(p);
    }
    let mut failed = point(AT + 21);
    failed.failure = Some(Failure::Closed);
    failed.alert = true;
    probes.push(failed);
    let mut missing = point(AT + 22);
    missing.failure = Some(Failure::Missing);
    missing.ms = None;
    probes.push(missing);
    let mut remote = point(AT + 23);
    remote.target = Target::Cloudflare;
    remote.status = Some(200);
    remote.recovery = true;
    probes.push(remote);
    let mut v = View::new(AT + 100);
    v.events.push(Entry::launch(
        AT,
        Some("PRIVATE_APP".into()),
        Some(39875),
        Action::Stop,
        false,
        "unconfirmed",
        Some("private"),
    ));
    let mut flows = Flows {
        drift: true,
        ..Flows::default()
    };
    flows.events.push(Entry {
        at: AT,
        app: Some("PRIVATE_APP".into()),
        port: Some(39875),
        source: Source::Resource,
        skydive: false,
        level: Level::Warning,
        label: "工作集持续增长",
        detail: "PRIVATE_DETAIL".into(),
        node: Some("PRIVATE_NODE".into()),
    });
    v.build(24, probes, Ok(flows));
    assert_eq!(v.quality.len(), 2);
    let local = &v.quality[1];
    assert_eq!(
        (local.success, local.count, local.missing, local.alerts),
        (20, 22, 1, 1)
    );
    assert_eq!((local.p50, local.p95), (Some(10.5), Some(19.0)));
    assert_eq!(v.quality[0].recoveries, 1);
    for string in ["PRIVATE", "39875", "Cloudflare", "private"] {
        assert!(!v.report.contains(string));
    }
    for string in [
        "95.2%",
        "代理 HTTPS",
        "本机 TCP",
        "偏离预期",
        "工作集",
        "未确认退出",
    ] {
        assert!(v.report.contains(string));
    }
    assert_eq!(v.events[0].at, AT + 23);
}

#[test]
fn exit_events_do_not_claim_a_launch_or_expose_a_port() {
    let j = Journal::new(None);
    for (action, status, error, label, warn) in [
        (Action::Stop, "closed", None, "已退出", false),
        (Action::Kill, "closed", None, "已强制结束", false),
        (
            Action::Stop,
            "skipped",
            Some("not_running"),
            "跳过正常退出",
            false,
        ),
        (
            Action::Stop,
            "unconfirmed",
            Some("exit_timeout"),
            "未确认退出",
            true,
        ),
        (
            Action::Kill,
            "unconfirmed",
            Some("kill_failed"),
            "强制结束后未确认退出",
            true,
        ),
    ] {
        j.launch(
            Some("private".into()),
            Some(39875),
            action,
            false,
            status,
            error,
        );
        let s = j.lock().unwrap();
        let event = s.launches.back().unwrap();
        assert!(event.source == Source::Stop);
        assert_eq!(event.label, label);
        assert_eq!(event.port, None);
        assert_eq!(event.level == Level::Warning, warn);
        assert!(!event.detail.contains("入口"));
    }
    assert!(j.recent().is_empty());
    let mut view = View::new(now());
    view.events
        .extend(j.lock().unwrap().launches.iter().cloned());
    view.build(24, vec![], Ok(Flows::default()));
    assert!(view.report.contains("有结束操作未完成"));
    for text in ["private", "39875", "重开", "重启", "有启动操作未通过检查"] {
        assert!(!view.report.contains(text));
    }
}

#[test]
fn trimming_the_timeline_does_not_change_quality_totals() {
    let mut v = View::new(AT + 500);
    let probes = (0..400).map(|i| point(AT + i)).collect();
    v.build(1, probes, Err("traffic_busy"));
    assert_eq!(v.events.len(), MAX_EVENTS);
    assert!(v.truncated && !v.issues.is_empty());
    assert_eq!(v.events.last().unwrap().at, AT + 100);
    assert_eq!(v.quality[0].success, 400);
    assert!(v.report.contains("400/400"));
}
