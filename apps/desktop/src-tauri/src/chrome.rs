//! The desktop only accepts a connection after an explicit opt-in. Each native
//! port gets a fresh session, even if the same Chrome profile reconnects.
mod model;
mod registration;
#[cfg(test)]
mod tests;
mod transport;

use model::{Action, Message, Profile};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tauri::{Manager, WebviewWindow};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::oneshot;
use tokio::time::timeout;
use transport::{read_frame, write_frame};

type Result<T> = std::result::Result<T, &'static str>;
type Writer = Arc<tokio::sync::Mutex<tokio::io::WriteHalf<NamedPipeServer>>>;
const MAX_CLIENTS: usize = 16;
const WAIT: Duration = Duration::from_secs(8);

#[derive(Default, Clone)]
pub(crate) struct Service(Arc<Mutex<State>>);
#[derive(Default)]
struct State {
    next: u32,
    generation: u32,
    listener: Option<tokio::task::JoinHandle<()>>,
    clients: BTreeMap<u32, Client>,
}
struct Client {
    task: tokio::task::JoinHandle<()>,
    writer: Writer,
    profile: Option<Profile>,
    pending: Option<Pending>,
}
struct Pending {
    request: u32,
    snapshot: bool,
    reply: oneshot::Sender<Result<()>>,
}

#[derive(Serialize)]
pub(crate) struct Status {
    registered: bool,
    damaged: bool,
    listening: bool,
    profiles: Vec<Connected>,
}
#[derive(Serialize)]
struct Connected {
    session: u32,
    #[serde(flatten)]
    profile: Profile,
}

impl Drop for State {
    fn drop(&mut self) {
        self.stop()
    }
}
impl State {
    fn serial(&mut self) -> Result<u32> {
        self.next = self.next.checked_add(1).ok_or("unavailable")?;
        Ok(self.next)
    }
    fn stop(&mut self) {
        self.generation = 0;
        if let Some(task) = self.listener.take() {
            task.abort()
        }
        for (_, client) in std::mem::take(&mut self.clients) {
            client.task.abort()
        }
    }
    fn disconnect(&mut self, id: u32) {
        if let Some(client) = self.clients.remove(&id) {
            client.task.abort()
        }
    }
    fn list(&self, (registered, damaged): (bool, bool)) -> Status {
        let profiles = self
            .clients
            .iter()
            .filter_map(|(&session, client)| {
                Some(Connected {
                    session,
                    profile: client.profile.clone()?,
                })
            })
            .collect();
        Status {
            registered,
            damaged,
            listening: self.listener.is_some(),
            profiles,
        }
    }
    fn snapshot(&mut self, id: u32, profile: Profile, request: Option<u32>) -> Result<()> {
        if !profile.valid() {
            return Err("invalid");
        }
        if self.clients.iter().any(|(&other, c)| {
            other != id
                && c.profile.as_ref().is_some_and(|p| {
                    p.id == profile.id || p.alias.to_lowercase() == profile.alias.to_lowercase()
                })
        }) {
            return Err("conflict");
        }
        let client = self.clients.get_mut(&id).ok_or("offline")?;
        if client
            .profile
            .as_ref()
            .is_some_and(|p| !p.successor(&profile))
        {
            return Err("stale");
        }
        client.profile = Some(profile);
        if let Some(request) = request {
            let p = client.pending.as_mut().ok_or("invalid")?;
            if p.request != request || p.snapshot {
                return Err("invalid");
            }
            p.snapshot = true
        }
        Ok(())
    }
    fn check(&self, action: &Action) -> Result<()> {
        let client = self.clients.get(&action.session).ok_or("offline")?;
        let profile = client.profile.as_ref().ok_or("offline")?;
        if client.pending.is_some() {
            return Err("busy");
        }
        action.validate(profile)
    }
    fn listen(&mut self, owner: Weak<Mutex<Self>>, name: String, peer: String) -> Result<()> {
        if self.listener.is_some() {
            return Ok(());
        }
        let server = |first| {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .in_buffer_size(65536)
                .out_buffer_size(4096)
                .create(&name)
        };
        let mut next = server(true).map_err(|_| "conflict")?;
        let epoch = self.serial()?;
        self.generation = epoch;
        self.listener = Some(tokio::spawn(async move {
            loop {
                if next.connect().await.is_err() {
                    break;
                }
                let Ok(new) = ServerOptions::new()
                    .reject_remote_clients(true)
                    .in_buffer_size(65536)
                    .out_buffer_size(4096)
                    .create(&name)
                else {
                    break;
                };
                let pipe = std::mem::replace(&mut next, new);
                if transport::verify_peer(&pipe, false, &peer).is_err() {
                    continue;
                }
                let Some(inner) = owner.upgrade() else { return };
                let Ok(mut state) = inner.lock() else { return };
                if state.generation != epoch {
                    return;
                }
                if state.clients.len() >= MAX_CLIENTS {
                    continue;
                }
                let Ok(id) = state.serial() else { break };
                let (read, write) = tokio::io::split(pipe);
                let writer = Arc::new(tokio::sync::Mutex::new(write));
                let weak = owner.clone();
                let reply = writer.clone();
                let task = tokio::spawn(async move {
                    let _ = receive(&weak, id, read, reply).await;
                    if let Some(s) = weak.upgrade() {
                        if let Ok(mut state) = s.lock() {
                            state.clients.remove(&id);
                        }
                    }
                });
                state.clients.insert(
                    id,
                    Client {
                        task,
                        writer,
                        profile: None,
                        pending: None,
                    },
                );
            }
            if let Some(s) = owner.upgrade() {
                if let Ok(mut state) = s.lock() {
                    if state.generation == epoch {
                        state.stop()
                    }
                }
            }
        }));
        Ok(())
    }
}

fn update<T>(owner: &Weak<Mutex<State>>, f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
    let service = owner.upgrade().ok_or("offline")?;
    let mut state = service.lock().map_err(|_| "offline")?;
    f(&mut state)
}
async fn receive(
    owner: &Weak<Mutex<State>>,
    id: u32,
    mut read: tokio::io::ReadHalf<NamedPipeServer>,
    writer: Writer,
) -> Result<()> {
    let mut ready = false;
    loop {
        let bytes = if ready {
            read_frame(&mut read).await
        } else {
            timeout(WAIT, read_frame(&mut read))
                .await
                .map_err(|_| "timeout")?
        }
        .map_err(|_| "offline")?;
        match serde_json::from_slice(&bytes).map_err(|_| "invalid")? {
            Message::Snapshot { profile, request } => {
                update(owner, |s| s.snapshot(id, profile, request))?;
                if !ready {
                    let reply = serde_json::json!({"type":"ready","session":id}).to_string();
                    write_frame(&mut *writer.lock().await, reply.as_bytes())
                        .await
                        .map_err(|_| "offline")?;
                    ready = true;
                }
            }
            Message::Result { request, ok, error } if ready => {
                update(owner, |s| {
                    let p = s
                        .clients
                        .get_mut(&id)
                        .and_then(|c| c.pending.take())
                        .ok_or("invalid")?;
                    if p.request != request || !p.snapshot {
                        return Err("invalid");
                    }
                    let _ = p.reply.send(model::outcome(ok, error.as_deref()));
                    Ok(())
                })?;
            }
            _ => return Err("invalid"),
        }
    }
}

impl Service {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.0.lock().map_err(|_| "unavailable")
    }
    async fn execute(&self, action: Action, visible: impl Fn() -> bool) -> Result<()> {
        let id = action.session;
        self.lock()?.check(&action)?;
        if action.kind == "setProxy" && action.mode.as_deref() == Some("local") {
            let port = action.port.ok_or("invalid")?;
            let available = tokio::task::spawn_blocking(move || crate::probe::check(port))
                .await
                .map_err(|_| "failed")??;
            if !available {
                return Err("port_closed");
            }
        }
        if !visible() {
            return Err("hidden");
        }
        let (writer, bytes, rx) = {
            let mut state = self.lock()?;
            state.check(&action)?;
            if action.kind == "disconnect" {
                state.disconnect(id);
                return Ok(());
            }
            let request = state.serial()?;
            let mut command = serde_json::to_value(&action).map_err(|_| "invalid")?;
            command["type"] = "command".into();
            command["request"] = request.into();
            let bytes = serde_json::to_vec(&command).map_err(|_| "invalid")?;
            let (reply, rx) = oneshot::channel();
            let client = state.clients.get_mut(&id).ok_or("offline")?;
            client.pending = Some(Pending {
                request,
                snapshot: false,
                reply,
            });
            (client.writer.clone(), bytes, rx)
        };
        let outcome = timeout(WAIT, async {
            write_frame(&mut *writer.lock().await, &bytes)
                .await
                .map_err(|_| "offline")?;
            rx.await.map_err(|_| "offline")?
        })
        .await
        .unwrap_or(Err("timeout"));
        if matches!(outcome, Err("timeout" | "offline")) {
            self.lock()?.disconnect(id)
        }
        outcome?;
        let state = self.lock()?;
        let profile = state
            .clients
            .get(&id)
            .and_then(|c| c.profile.as_ref())
            .ok_or("offline")?;
        if !action.verified(profile) {
            return Err("verify");
        }
        Ok(())
    }
}

fn visible(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
}
#[tauri::command]
pub(crate) async fn chrome_status(
    window: WebviewWindow,
    state: tauri::State<'_, Service>,
) -> Result<Status> {
    if !visible(&window) {
        return Err("hidden");
    }
    let registered = registration::status();
    Ok(state.lock()?.list(registered))
}
#[tauri::command]
pub(crate) async fn chrome_link(window: WebviewWindow, enabled: bool) -> Result<()> {
    if !visible(&window) {
        return Err("hidden");
    }
    let gate = window.state::<crate::launch::batch::Gate>();
    let _running = gate.acquire()?;
    let service = window.state::<Service>();
    if !enabled {
        service.lock()?.stop();
        return Ok(());
    }
    if registration::status() != (true, false) {
        return Err("host_missing");
    }
    let name = transport::name().map_err(|_| "unavailable")?;
    let owner = Arc::downgrade(&service.0);
    let result = service
        .lock()?
        .listen(owner, name, registration::HOST.to_owned());
    result
}
#[tauri::command]
pub(crate) async fn chrome_action(window: WebviewWindow, action: Action) -> Result<()> {
    let service = window.state::<Service>().inner().clone();
    if !visible(&window) {
        return Err("hidden");
    }
    let gate = window.state::<crate::launch::batch::Gate>();
    let _running = gate.acquire()?;
    service.execute(action, || visible(&window)).await
}
#[tauri::command]
pub(crate) async fn chrome_registration(window: WebviewWindow, install: bool) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move||{
        if !visible(&window){return Err("hidden")}
        let gate=window.state::<crate::launch::batch::Gate>();
        let _running=gate.acquire()?;
        let state=window.state::<Service>();
        if state.lock()?.listener.is_some(){return Err("busy")}
        let message=if install{
            "仅为当前 Windows 用户登记此目录的 Chrome 本机消息连接器？\n不会安装扩展、读取个人资料、切换代理或启动 Chrome。移动此目录前请先移除注册。"
        }else{
            "移除本目录的 Chrome 本机消息连接器注册？\n不会删除个人资料或还原代理。需要还原时，请在相应扩展中交还控制。"
        };
        if !crate::tray::confirm(&window,"LapraShift · Chrome 管理",message){return Err("cancelled")}
        if !visible(&window){return Err("hidden")}
        if state.lock()?.listener.is_some(){return Err("busy")}
        registration::change(install)
    }).await.map_err(|_|"failed")?
}

pub(crate) fn exit_notice(app: &tauri::AppHandle) -> &'static str {
    if app.try_state::<Service>().is_some_and(|s| {
        s.lock().is_ok_and(|s| {
            s.clients.values().any(|c| {
                c.profile
                    .as_ref()
                    .is_some_and(|p| p.proxy.control == "ours")
            })
        })
    }) {
        "\n\nChrome 仍有资料使用此扩展的代理设置。退出会断开连接并保留设置。如需还原，请取消并在 Chrome 管理中交还控制。"
    } else {
        ""
    }
}
