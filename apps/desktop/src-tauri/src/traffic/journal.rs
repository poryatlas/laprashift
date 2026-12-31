use super::{diagnostics::Kind::*, report::Builder, Query, Report, Result, Service};
use crate::journal::{Entry, Flows, Level::*, Source::*};
use tauri::{AppHandle, Manager};

pub(crate) fn events(app: &AppHandle, hours: u32) -> (u64, Result<Flows>) {
    snapshot(&app.state::<Service>(), hours, super::now)
}

fn snapshot(state: &Service, hours: u32, clock: impl FnOnce() -> u64) -> (u64, Result<Flows>) {
    // Saving a tick advances the timestamp of the entire open minute.
    // Capture the shared journal cutoff only after excluding concurrent saves.
    let history = state.0.history.try_lock().map_err(|_| "traffic_busy");
    let at = clock();
    let flows = history.and_then(|mut store| read(&mut store, at, hours));
    (at, flows)
}

fn read(store: &mut super::Store, at: u64, hours: u32) -> Result<Flows> {
    let mut builder = Builder::new(
        at,
        Query {
            hours,
            port: None,
            node: None,
            app: None,
        },
    )?;
    builder.event_limit = crate::journal::MAX_EVENTS;
    let report = store.read_report(at, builder)?;
    Ok(into_flows(report))
}

#[test]
fn journal_cutoff_cannot_drop_the_current_minute_during_a_save() {
    use super::{Meter, Observations, Store};
    let state = Service::new(Store::memory());
    let mut draft = None;
    let mut meter = Meter::default();
    let at = 1_800_000_000_000;
    {
        let mut db = state.history().unwrap();
        for time in [at, at + 5000] {
            let bucket = meter.tick(time, 10808, 5000, None, Observations::default());
            db.save(&mut draft, &bucket).unwrap();
        }
        assert_eq!(read(&mut db, at + 4000, 1).unwrap().samples, 0);
        assert!(matches!(
            snapshot(&state, 1, || at + 5000).1,
            Err("traffic_busy")
        ));
    }
    let (cutoff, flows) = snapshot(&state, 1, || {
        assert!(state.0.history.try_lock().is_err());
        at + 5000
    });
    assert_eq!(cutoff, at + 5000);
    assert_eq!(flows.unwrap().samples, 2);
}

pub(super) fn into_flows(report: Report) -> Flows {
    let has = |kind| report.event_kinds.contains(&kind);
    let mut flows = Flows {
        lost: has(SourceLost),
        drift: has(Drift),
        delay: has(Delay),
        exit: has(Exited),
        gap: has(Gap),
        resource: has(MemoryGrowth) || has(CpuHigh) || has(ProcessGrowth),
        partial: report.event_overflow || report.truncated,
        samples: report.count,
        valid: report.valid,
        events: Vec::with_capacity(report.events.len()),
    };
    for event in report.events {
        let (source, level, label, unit) = match event.kind {
            Baseline => (Traffic, Info, "建立采样基线", ""),
            Gap => (Traffic, Warning, "采样中断或计数异常", ""),
            SourceLost => (Traffic, Warning, "内核数据中断", ""),
            SourceRestored => (Traffic, Recovery, "内核数据恢复", ""),
            Exited => (Traffic, Warning, "疑似应用退出", ""),
            Resumed => (Traffic, Recovery, "再次发现应用", ""),
            Replaced => (Traffic, Info, "整组连接替换", "条新连接"),
            Delay => (Traffic, Warning, "参考延迟告警", "ms"),
            Normal => (Traffic, Recovery, "参考延迟恢复", "ms"),
            DelayExpired => (Traffic, Info, "测速过期，未确认恢复", ""),
            Drift => (Traffic, Warning, "节点偏离", ""),
            Aligned => (Traffic, Recovery, "节点恢复一致", ""),
            Watch => (Traffic, Info, "开始核对节点", ""),
            Unwatch => (Traffic, Info, "停止核对节点", ""),
            NodeChanged => (Traffic, Info, "观察到节点变化", ""),
            MemoryGrowth => (Resource, Warning, "工作集持续增长", "MiB"),
            MemoryStable => (Resource, Recovery, "工作集增长趋稳", "MiB"),
            CpuHigh => (Resource, Warning, "应用 CPU 持续偏高", "%"),
            CpuNormal => (Resource, Recovery, "应用 CPU 回落", "%"),
            ProcessGrowth => (Resource, Warning, "进程数持续增加", "个进程"),
            ProcessNormal => (Resource, Recovery, "进程数回落", "个进程"),
        };
        flows.events.push(Entry {
            at: event.at,
            source,
            level,
            label,
            app: event.app,
            skydive: false,
            node: event.node,
            port: Some(event.port),
            detail: event
                .value
                .filter(|_| !unit.is_empty())
                .map(|v| format!("{v} {unit}"))
                .unwrap_or_default(),
        });
    }
    flows
}
