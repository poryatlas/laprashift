//! One in-memory authorization for one window of one native connection.
//! Only a current, revision-bound review can hold tab IDs across rounds.
use super::{oneshot, Action, Duration, Manager, Origin, Profile, Result, Service, State};
use serde::{Deserialize, Serialize};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[cfg(test)]
mod acceptance;
#[cfg(test)]
mod tests;

const MINUTE: u64 = 60_000;
pub(super) const LIMIT: usize = 5;
pub(super) const DAY: u64 = 1_440 * MINUTE;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Options {
    pub(super) session: u32,
    pub(super) window_id: u32,
    pub(super) group: bool,
    pub(super) duplicates: bool,
    pub(super) idle_minutes: Option<u32>,
    interval_minutes: u32,
}

impl Options {
    fn valid(self) -> bool {
        matches!(self.interval_minutes, 15 | 30 | 60 | 120)
            && self.idle_minutes.is_none_or(super::model::idle_threshold)
            && (self.group || self.duplicates || self.idle_minutes.is_some())
    }
    fn period(self) -> u64 {
        u64::from(self.interval_minutes) * MINUTE
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Change {
    Start { token: u32, allow_group: bool },
    Review { token: u32, revision: u32 },
    Submit { proof: Proof, action: Box<Action> },
    Stop { token: u32 },
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Proof {
    token: u32,
    review_at: u64,
    last_at: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct Preview {
    token: u32,
    actions: Vec<Action>,
}
struct Draft {
    token: u32,
    options: Options,
    revision: u32,
    created: Instant,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    token: u32,
    options: Options,
    running: bool,
    next_at: Option<u64>,
    last_at: Option<u64>,
    result: Option<&'static str>,
    count: usize,
    review_at: Option<u64>,
    review: Vec<Action>,
}

impl View {
    // Reviews are valid throughout the interval. Once the timer fires,
    // both dispatch and completion must be within a minute of the due time.
    fn on_time(&self, at: u64) -> bool {
        self.next_at.is_some_and(|due| {
            let start = if self.running {
                due
            } else {
                due.saturating_sub(self.options.period())
            };
            start.saturating_sub(at) < MINUTE && at.saturating_sub(due) < MINUTE
        })
    }
}

struct Plan {
    view: View,
    // Dropping the sender wakes a sleeping task. A request already in flight
    // must still consume its own snapshot and reply, even after Stop.
    _cancel: oneshot::Sender<()>,
}
#[derive(Default)]
pub(super) struct Scheduler {
    draft: Option<Draft>,
    plan: Option<Plan>,
}

impl Scheduler {
    pub(super) fn view(&self) -> Option<View> {
        self.plan.as_ref().map(|plan| plan.view.clone())
    }
    pub(super) fn token(&self) -> Option<u32> {
        self.plan.as_ref().map(|p| p.view.token)
    }
    pub(super) fn reconcile(&mut self, session: u32, profile: Option<&Profile>) {
        let lost = |options: Options| {
            options.session == session
                && !profile.is_some_and(|p| p.can_schedule(options.window_id))
        };
        if self.draft.as_ref().is_some_and(|d| {
            lost(d.options)
                || (d.options.session == session
                    && profile.is_some_and(|p| p.revision != d.revision))
        }) {
            self.draft = None;
        }
        if self.plan.as_ref().is_some_and(|p| lost(p.view.options)) {
            self.plan = None;
        } else if let Some(plan) = &mut self.plan {
            let view = &mut plan.view;
            if view.options.session == session
                && view
                    .review
                    .iter()
                    .any(|a| profile.is_none_or(|p| a.revision != p.revision))
            {
                view.review.clear();
                view.review_at = None;
                if view.result == Some("review") {
                    view.result = Some("stale");
                }
            }
        }
    }
    fn current(&mut self, token: u32) -> Result<&mut View> {
        self.plan
            .as_mut()
            .map(|p| &mut p.view)
            .filter(|v| v.token == token)
            .ok_or("stale")
    }
    pub(super) fn stop(&mut self, token: u32) -> Result<()> {
        self.current(token)?;
        self.plan = None;
        Ok(())
    }
    pub(super) fn consume(&mut self, proof: Proof, action: &Action) -> Result<()> {
        let view = self.current(proof.token)?;
        let at = now();
        // Time can move backwards without leaving this interval. Do not
        // authorize an age-based action using a review from the future.
        if !view.on_time(at) || view.review_at.is_some_and(|created| at < created) {
            view.review.clear();
            view.review_at = None;
            if view.result == Some("review") {
                view.result = Some("stale");
            }
            return Err("stale");
        }
        if view.running
            || view.review_at != Some(proof.review_at)
            || view.last_at != proof.last_at
            || !view.review.iter().any(|item| item.contains(action))
        {
            return Err("stale");
        }
        view.review.clear();
        view.review_at = None;
        Ok(())
    }
    pub(super) fn authorize(&mut self, token: u32, action: &Action) -> Result<()> {
        let view = self.current(token)?;
        // Never dispatch a destructive action in the background, even if it
        // came from the same list as an authorized automatic group.
        if action.session != view.options.session
            || !(action.kind == "refresh"
                || (view.options.group
                    && action.kind == "classifyTabs"
                    && action.window_id == Some(view.options.window_id)
                    && action.count() <= LIMIT))
        {
            return Err("blocked");
        }
        if !view.running {
            return Err("stale");
        }
        // A suspended machine or a clock adjustment must not cause catch-up batches.
        if !view.on_time(now()) {
            return Err("clock");
        }
        Ok(())
    }
}

impl State {
    pub(super) fn refresh_review(&mut self, token: u32, revision: u32) -> Result<()> {
        let view = self.scheduler.current(token)?;
        if view.running || view.next_at.is_none() {
            return Err("busy");
        }
        let at = now();
        if !view.on_time(at) {
            return Err("stale");
        }
        let mut options = view.options;
        options.group = false;
        let profile = self.target(options)?;
        if profile.revision != revision {
            return Err("stale");
        }
        let review = profile.scheduled_actions(options, at);
        let view = self.scheduler.current(token)?;
        view.review = review;
        view.review_at = Some(at);
        Ok(())
    }
    fn finish_round(&mut self, token: u32, result: Result<usize>) -> Result<bool> {
        let mut options = self.scheduler.current(token)?.options;
        options.group = false;
        let at = now();
        // Grouping may have changed the revision. Compute all manual
        // suggestions against the final snapshot under the same lock.
        // A group already acknowledged by Chrome remains completed even if
        // its reply arrived too late to trust the accompanying review.
        let completed = result.unwrap_or_default();
        let mut result = result.and_then(|_| {
            self.target(options)
                .map(|profile| profile.scheduled_actions(options, at))
        });
        let view = self.scheduler.current(token)?;
        let mut resume = matches!(result, Ok(_) | Err("stale" | "busy" | "protected"));
        // A busy gate may skip dispatch, or a reply may arrive after a
        // suspension. Never publish a late review or rearm the timer.
        if resume && !view.on_time(at) {
            result = Err("clock");
            resume = false;
        }
        view.running = false;
        view.result = Some(match &result {
            Err(reason) => *reason,
            Ok(_) if completed > 0 => "classifyTabs",
            Ok(review) if review.is_empty() => "empty",
            Ok(_) => "review",
        });
        view.last_at = Some(at);
        view.review_at = result.is_ok().then_some(at);
        view.count = completed;
        view.review = result.unwrap_or_default();
        view.next_at = resume.then(|| at + view.options.period());
        Ok(resume)
    }
    fn target(&self, options: Options) -> Result<&Profile> {
        let client = self.clients.get(&options.session).ok_or("offline")?;
        if client.pending.is_some() {
            return Err("busy");
        }
        let profile = client.profile.as_ref().ok_or("offline")?;
        if !profile.can_schedule(options.window_id) {
            return Err("blocked");
        }
        Ok(profile)
    }
    pub(super) fn preview(&mut self, options: Options, revision: u32) -> Result<Preview> {
        self.scheduler.draft = None;
        if !options.valid() {
            return Err("invalid");
        }
        if self.scheduler.plan.is_some() {
            return Err("busy");
        }
        let profile = self.target(options)?;
        if profile.revision != revision {
            return Err("stale");
        }
        let actions = profile.scheduled_actions(options, now());
        let token = self.serial()?;
        self.scheduler.draft = Some(Draft {
            token,
            options,
            revision,
            created: Instant::now(),
        });
        Ok(Preview { token, actions })
    }
    pub(super) fn start(
        &mut self,
        change: Change,
    ) -> Result<(u32, Duration, oneshot::Receiver<()>)> {
        let Change::Start { token, allow_group } = change else {
            return Err("invalid");
        };
        let draft = self
            .scheduler
            .draft
            .take()
            .filter(|d| d.token == token)
            .ok_or("stale")?;
        let options = draft.options;
        if draft.created.elapsed() >= Duration::from_secs(60)
            || self.scheduler.plan.is_some()
            || self.target(options)?.revision != draft.revision
        {
            return Err("stale");
        }
        if options.group != allow_group {
            return Err("invalid");
        }
        let (cancel, rx) = oneshot::channel();
        self.scheduler.plan = Some(Plan {
            view: View {
                token,
                options,
                running: false,
                next_at: Some(now() + options.period()),
                last_at: None,
                result: None,
                count: 0,
                review_at: None,
                review: Vec::new(),
            },
            _cancel: cancel,
        });
        Ok((token, Duration::from_millis(options.period()), rx))
    }
}

impl Service {
    async fn round(&self, token: u32, gate: &crate::launch::batch::Gate) -> Result<usize> {
        let (options, revision) = {
            let mut state = self.lock()?;
            let view = state.scheduler.current(token)?;
            view.running = true;
            let options = view.options;
            (options, state.target(options)?.revision)
        };
        self.dispatch(
            Action::refresh(options.session, revision),
            || true,
            Origin::Timer(token, gate),
        )
        .await?;
        let next = {
            let state = self.lock()?;
            state
                .target(options)?
                .scheduled_actions(options, now())
                .into_iter()
                .find(|a| a.kind == "classifyTabs")
        };
        let Some(action) = next else { return Ok(0) };
        let count = action.count();
        self.dispatch(action, || true, Origin::Timer(token, gate))
            .await?;
        Ok(count)
    }
}

pub(super) async fn run(
    app: tauri::AppHandle,
    token: u32,
    interval: Duration,
    cancel: oneshot::Receiver<()>,
) {
    let gate = app.state::<crate::launch::batch::Gate>();
    let service = app.state::<Service>();
    repeat(&service, &gate, token, interval, cancel).await;
}

async fn repeat(
    service: &Service,
    gate: &crate::launch::batch::Gate,
    token: u32,
    interval: Duration,
    mut cancel: oneshot::Receiver<()>,
) {
    // Fixed delay from completion avoids overlapping runs and catch-up.
    while tokio::time::timeout(interval, &mut cancel).await.is_err() {
        let result = service.round(token, gate).await;
        if service
            .lock()
            .and_then(|mut s| s.finish_round(token, result))
            != Ok(true)
        {
            return;
        }
    }
}
