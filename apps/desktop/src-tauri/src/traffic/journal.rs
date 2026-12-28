use super::{diagnostics::Kind::*, report::Builder, Query, Report, Result, Service};
use crate::journal::{Entry, Flows, Level::*, Source::*};
use tauri::{AppHandle, Manager};

pub(crate) fn events(app: &AppHandle, at: u64, hours: u32) -> Result<Flows> {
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
    let state = app.state::<Service>();
    let report = state
        .0
        .history
        .try_lock()
        .map_err(|_| "traffic_busy")?
        .read_report(at, builder)?;
    Ok(into_flows(report))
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
