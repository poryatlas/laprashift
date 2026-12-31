use super::{Action, Failure, Probe, Result, Target, MAX_EVENTS};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Source {
    Launch,
    Stop,
    Quality,
    Traffic,
    Resource,
}
#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    Info,
    Warning,
    Recovery,
}

#[derive(Serialize, Clone)]
pub(crate) struct Entry {
    pub at: u64,
    pub source: Source,
    pub level: Level,
    pub label: &'static str,
    pub app: Option<String>,
    pub skydive: bool,
    pub node: Option<String>,
    pub port: Option<u16>,
    pub detail: String,
}

impl Entry {
    pub(super) fn launch(
        at: u64,
        app: Option<String>,
        port: Option<u16>,
        action: Action,
        skydive: bool,
        status: &str,
        error: Option<&str>,
    ) -> Self {
        if action != Action::Start {
            return Self::stop(at, app, action == Action::Kill, skydive, status, error);
        }
        let label = match status {
            "submitted" => "已提交启动",
            "verified" => "内置启动验证通过",
            "failed" => "启动失败",
            _ => "跳过启动",
        };
        let detail = match error {
            Some("port_closed") => "入口不可达",
            Some("already_running") => "应用已在运行",
            Some("saved_changed" | "stale_plan") => "启动计划已变化",
            Some("unsupported_proxy") => "当前应用不支持该入口",
            Some(_) if status == "submitted" => "已提交，但后续检查未通过",
            Some(_) => "请复查应用位置、版本与启动条件",
            None if port.is_some() => "指定入口",
            None => "沿用原设置",
        };
        let level = if error.is_some() && error != Some("already_running") {
            Level::Warning
        } else {
            Level::Info
        };
        Self {
            at,
            app,
            port,
            label,
            level,
            skydive,
            source: Source::Launch,
            node: None,
            detail: detail.into(),
        }
    }

    fn stop(
        at: u64,
        app: Option<String>,
        force: bool,
        skydive: bool,
        status: &str,
        error: Option<&str>,
    ) -> Self {
        let label = match (force, status) {
            (false, "closed") => "已退出",
            (true, "closed") => "已强制结束",
            (false, "unconfirmed") => "未确认退出",
            (true, "unconfirmed") => "强制结束后未确认退出",
            (false, _) => "跳过正常退出",
            (true, _) => "跳过强制结束",
        };
        let detail = match error {
            Some("not_running") => "应用已不在运行",
            Some("stop_unsupported") => "请在应用内退出",
            Some("instance_changed" | "target_changed" | "saved_changed" | "stale_plan") => {
                "目标已变化，请重新检查当前实例"
            }
            Some("exit_timeout") => "等待退出超时，未追加结束请求",
            Some("exit_failed") => "应用拒绝或退出请求失败，未强制结束",
            Some("kill_failed") => "无法强制结束桌面主进程",
            Some(_) => "请复查应用位置、版本与进程身份",
            None => "已确认原桌面实例退出",
        };
        Self {
            at,
            app,
            port: None,
            label,
            level: if error.is_some_and(|e| e != "not_running") {
                Level::Warning
            } else {
                Level::Info
            },
            skydive,
            source: Source::Stop,
            node: None,
            detail: detail.into(),
        }
    }

    fn quality(p: &Probe, label: &'static str, level: Level, desc: &str) -> Self {
        let target = match p.target {
            Target::Local => "本机 TCP",
            Target::Microsoft => "Microsoft HTTPS",
            Target::Cloudflare => "Cloudflare HTTPS",
        };
        Self {
            at: p.at,
            app: None,
            node: None,
            port: Some(p.port),
            label,
            level,
            skydive: false,
            source: Source::Quality,
            detail: if desc.is_empty() {
                target.into()
            } else {
                format!("{target} · {desc}")
            },
        }
    }
}

#[derive(Default)]
pub(crate) struct Flows {
    pub resource: bool,
    pub lost: bool,
    pub drift: bool,
    pub delay: bool,
    pub exit: bool,
    pub gap: bool,
    pub events: Vec<Entry>,
    pub partial: bool,
    pub samples: u32,
    pub valid: u32,
}

#[derive(Serialize)]
pub(super) struct Stats {
    pub port: u16,
    pub target: Target,
    pub count: usize,
    pub success: usize,
    pub missing: usize,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
    pub alerts: usize,
    pub recoveries: usize,
    pub last: u64,
    pub trend: Vec<Interval>,
}

#[derive(Serialize)]
pub(super) struct Interval {
    pub at: u64,
    pub count: usize,
    pub success: usize,
    pub missing: usize,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
}

// Groups are already in chronological order. Emit only buckets with actual
// observations; empty time slots and unsuccessful probes must stay distinct.
fn trend(rows: &[&Probe], hours: u32, now: u64) -> Vec<Interval> {
    let span = u64::from(hours) * 3_600_000;
    let start = (now / 60_000 * 60_000 + 60_000).saturating_sub(span);
    let step = (span / 72).max(60_000);
    let index = |p: &Probe| p.at.saturating_sub(start) / step;
    rows.chunk_by(|left, right| index(left) == index(right))
        .map(|bucket| {
            let mut times: Vec<_> = bucket
                .iter()
                .filter(|p| p.failure.is_none())
                .filter_map(|p| p.ms)
                .collect();
            let (p50, p95) = percentiles(&mut times);
            Interval {
                at: start + index(bucket[0]) * step,
                count: bucket.len(),
                success: times.len(),
                missing: bucket
                    .iter()
                    .filter(|p| p.failure == Some(Failure::Missing))
                    .count(),
                p50,
                p95,
            }
        })
        .collect()
}

fn percentiles(times: &mut [f64]) -> (Option<f64>, Option<f64>) {
    let n = times.len();
    if n == 0 {
        return (None, None);
    }
    times.sort_unstable_by(f64::total_cmp);
    (
        Some((times[(n - 1) / 2] + times[n / 2]) / 2.0),
        Some(times[(n * 95).div_ceil(100) - 1]),
    )
}

#[derive(Serialize, Default)]
pub(crate) struct View {
    pub at: u64,
    pub revision: u64,
    pub token: u64,
    pub events: Vec<Entry>,
    pub(super) quality: Vec<Stats>,
    pub issues: Vec<&'static str>,
    pub coverage: String,
    pub advice: Vec<&'static str>,
    pub truncated: bool,
    pub report: String,
}

#[derive(Default)]
struct Evidence {
    local: bool,
    tls: bool,
    remote: bool,
    missing: bool,
    delay: bool,
    source: bool,
    route: bool,
    resource: bool,
    application: bool,
    launch: bool,
    stop: bool,
}

impl Evidence {
    fn assess(self, advice: &mut Vec<&'static str>) {
        if self.local {
            advice.push("本机 TCP 曾连接失败。先检查入口端口和代理程序的监听状态，再复测 HTTPS。");
        }
        if self.tls {
            advice.push("曾在 TLS 阶段失败。核对系统时间和证书信任设置。");
        }
        if self.remote {
            advice.push("本机入口可达后，代理转发或目标响应曾异常。用同一入口对照两个检测目标，再查看上游网络与服务状态。");
        }
        if self.source {
            advice.push("内核数据曾中断。核对 Clash Verge Rev 是否运行以及入口是否匹配。管道不可读不能证明应用已断网。");
        }
        if self.route {
            advice.push("应用曾连续偏离预期节点。请对照当时的分流规则、预期节点及直连选项。");
        }
        if self.delay {
            advice.push("内核已有测速曾持续偏高。对照测量时间和应用响应，检查节点与上游链路。");
        }
        if self.resource {
            advice.push("应用出现过资源异常。按应用查看流量历史中的工作集和 CPU 趋势，核对当时的工作负载。持续增长不能单独证明内存泄漏。");
        }
        if self.application {
            advice.push("采样曾连续未发现应用。请核对是否主动关闭或更新了应用，再检查连接。");
        }
        if self.launch {
            advice.push("有启动操作未通过检查。查看启动事件的原因，先核对现有实例与入口。");
        }
        if self.stop {
            advice.push("有结束操作未完成。请重新检查当前实例，必要时在应用内退出。");
        }
        if self.missing {
            advice.push("检测或采样存在缺口。请对照休眠、暂停与采集状态，缺口不计作网络失败。");
        }
        if advice.is_empty() {
            advice.push(
                "当前记录不足以定位异常。可先检测本机入口，再对照代理 HTTPS 和应用实际连接。",
            );
        }
    }
}

impl View {
    pub(super) fn new(at: u64) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    pub(super) fn build(&mut self, hours: u32, mut probes: Vec<Probe>, flows: Result<Flows>) {
        let mut evidence = Evidence::default();
        let mut flow_summary = None;
        match flows {
            Ok(f) => {
                evidence.source = f.lost;
                evidence.route = f.drift;
                evidence.delay = f.delay;
                evidence.application = f.exit;
                evidence.resource = f.resource;
                evidence.missing = f.gap;
                self.truncated |= f.partial;
                flow_summary = Some((f.samples, f.valid));
                self.events.extend(f.events);
            }
            Err("traffic_busy") => self
                .issues
                .push("流量历史正在写入，请刷新以补全流量与资源事件。"),
            Err(_) => self
                .issues
                .push("流量与资源历史暂时无法读取，其他记录仍可查看。"),
        }
        for e in self.events.iter().filter(|e| e.level == Level::Warning) {
            match e.source {
                Source::Resource => evidence.resource = true,
                Source::Launch => evidence.launch = true,
                Source::Stop => evidence.stop = true,
                _ => {}
            }
        }
        probes.sort_by_key(|p| p.at);
        let mut groups = BTreeMap::new();
        let mut missing = 0;
        for p in &probes {
            groups
                .entry((p.port, p.target))
                .or_insert_with(Vec::new)
                .push(p);
            if p.gap {
                evidence.missing = true;
                self.events.push(Entry::quality(
                    p,
                    "质量采样中断",
                    Level::Warning,
                    "间隔异常，未补测",
                ));
            }
            let message = match p.failure {
                None => "检测成功",
                Some(Failure::Missing) => {
                    evidence.missing = true;
                    missing += 1;
                    "检测未完成"
                }
                Some(Failure::Closed) => {
                    evidence.local = true;
                    "本机端口不可达"
                }
                Some(Failure::LocalTimeout) => {
                    evidence.local = true;
                    "本机端口超时"
                }
                Some(Failure::Tls) => {
                    evidence.tls = true;
                    "TLS 握手失败"
                }
                Some(Failure::Http) => {
                    evidence.remote = true;
                    "响应状态异常"
                }
                Some(Failure::Timeout) => {
                    evidence.remote = true;
                    "检测超时"
                }
                Some(Failure::Connect) => {
                    evidence.remote = true;
                    "代理连接失败"
                }
                Some(Failure::Request) => {
                    evidence.remote = true;
                    "请求失败"
                }
            };
            let (label, level) = if p.alert {
                ("质量连续失败", Level::Warning)
            } else if p.recovery {
                ("质量检测恢复", Level::Recovery)
            } else if p.failure.is_some() {
                (message, Level::Warning)
            } else if p.first {
                ("首次检测成功", Level::Info)
            } else {
                continue;
            };
            let mut detail = if p.failure.is_some() && !p.alert {
                String::new()
            } else {
                message.to_owned()
            };
            if let Some(status) = p.status {
                let _ = write!(detail, " HTTP {status}");
            }
            if let Some(ms) = p.ms {
                let _ = write!(detail, " {ms:.1} ms");
            }
            self.events
                .push(Entry::quality(p, label, level, detail.trim()));
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(_, rows)| std::cmp::Reverse(rows.last().map_or(0, |p| p.at)));
        if groups.len() > 128 {
            self.truncated = true;
            groups.truncate(128);
        }
        for ((port, target), rows) in groups {
            let mut times = rows
                .iter()
                .filter(|p| p.failure.is_none())
                .filter_map(|p| p.ms)
                .collect::<Vec<_>>();
            let (p50, p95) = percentiles(&mut times);
            self.quality.push(Stats {
                port,
                target,
                count: rows.len(),
                success: times.len(),
                p50,
                p95,
                missing: rows
                    .iter()
                    .filter(|p| p.failure == Some(Failure::Missing))
                    .count(),
                alerts: rows.iter().filter(|p| p.alert).count(),
                recoveries: rows.iter().filter(|p| p.recovery).count(),
                last: rows.last().map_or(0, |p| p.at),
                trend: trend(&rows, hours, self.at),
            });
        }
        self.events.sort_by_key(|e| std::cmp::Reverse(e.at));
        if self.events.len() > MAX_EVENTS {
            self.truncated = true;
            self.events.truncate(MAX_EVENTS);
        }
        evidence.assess(&mut self.advice);
        self.summarize(hours, &probes, missing, flow_summary);
    }

    // Output is built from aggregates and fixed labels only. No interpolation
    // of entry details, app/node names, ports, paths or user-provided text.
    fn summarize(
        &mut self,
        hours: u32,
        probes: &[Probe],
        missing: usize,
        flow: Option<(u32, u32)>,
    ) {
        let mut text = format!("LapraShift · 本机诊断摘要\n近 {hours} 小时 · 所有来源\n");
        for issue in &self.issues {
            let _ = writeln!(text, "{issue}");
        }
        if !self.coverage.is_empty() {
            let _ = writeln!(text, "{}", self.coverage);
        }
        if self.truncated {
            text.push_str("部分较早记录或分组已省略，事件计数仅覆盖当前列表。\n");
        }
        if let Some((n, valid)) = flow {
            let _ = writeln!(text, "流量采样 {n} 次 · 有效区间 {valid} 次");
        }
        let _ = writeln!(text, "质量检测 {} 次 · 缺测 {missing} 次", probes.len());
        for local in [true, false] {
            let selected = probes
                .iter()
                .filter(|p| (p.target == Target::Local) == local);
            let count = selected
                .clone()
                .filter(|p| p.failure != Some(Failure::Missing))
                .count();
            if count == 0 {
                continue;
            }
            let mut times = selected
                .filter(|p| p.failure.is_none())
                .filter_map(|p| p.ms)
                .collect::<Vec<_>>();
            let (p50, p95) = percentiles(&mut times);
            let name = if local { "本机 TCP" } else { "代理 HTTPS" };
            let _ = write!(
                text,
                "{name} · 成功 {}/{count} 次（{:.1}%）",
                times.len(),
                times.len() as f64 * 100.0 / count as f64
            );
            if let (Some(a), Some(b)) = (p50, p95) {
                let _ = write!(text, " · 中位数 {a:.1} ms · P95 {b:.1} ms");
            }
            text.push('\n');
        }
        let labels: BTreeSet<_> = self.events.iter().map(|e| e.label).collect();
        let _ = writeln!(
            text,
            "事件 {} 条（启动与结束仅限本次运行）",
            self.events.len()
        );
        for label in labels {
            let _ = writeln!(
                text,
                "{label} · {} 次",
                self.events.iter().filter(|e| e.label == label).count()
            );
        }
        text.push_str("\n排查建议\n");
        text.push_str(&self.advice.join("\n"));
        self.report = text;
    }
}
