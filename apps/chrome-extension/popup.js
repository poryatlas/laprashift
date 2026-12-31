import { tabPermissions, validName } from "./profile.mjs";

const byId = id => document.getElementById(id);
const alias = byId("alias");
const tabs = byId("tabs");
const connect = byId("connect");
const release = byId("release");
const notice = byId("notice");
const access = byId("access");
const accessLabels = { granted: "已授权", partial: "部分授权", none: "未授权", unknown: "未能核实" };
const messages = {
  offline: "连接已断开。请确认桌面端已运行并已注册本机消息主机，再手动连接。",
  timeout: "读取 Chrome 状态超时，已取消本次连接。请稍后重试。",
  alias: "请输入 1 至 24 个字符的别名，不能包含控制字符。",
  identity: "无法读取或保存资料别名和标识，请检查扩展存储后重试。",
  permission: "请核对 Chrome 的标签页与分组权限。要管理标签页，请重新授权。只管理窗口与代理时，请取消勾选后重试。",
  limit: "暂时无法连接。此资料最多支持 32 个普通窗口和 500 个标签页。",
  protocol: "通信协议不匹配，请核对桌面端和扩展版本。",
  storage: "无法读取本资料的保护规则或整理历史。请检查扩展存储，暂时可取消标签授权只管理窗口与代理。",
  busy: "这份资料正在连接中。",
  blocked: "代理由其他扩展或策略控制，无法更改。",
  verify: "未能核实代理设置，请检查 Chrome 中的当前状态。",
  released: "已清除 LapraShift 的代理设置，请用新请求核对实际连接。",
  failed: "操作失败，请重新打开弹窗并核对扩展权限。",
};
const controls = {
  ours: "由 LapraShift 控制",
  available: "LapraShift 未接管",
  other: "其他扩展正在控制",
  policy: "Chrome 或策略限制了代理控制",
};
const hints = {
  ours: "断开连接后设置仍可能保留。桌面端离线时，也可在此交还控制。",
  available: "安装和连接时不会切换代理。所有普通窗口共享设置，切换前请先暂停其他代理扩展。",
  other: "可清除 LapraShift 的旧设置，避免其他扩展退出后旧代理再次生效。当前扩展的设置会保留。",
  policy: "当前设置无法由 LapraShift 更改。",
};

let state;
let problem;
let generation = 0;
let latestPoll = 0;
let busy = "";
let releasing = false;
let canRelease = false;
let aliasEdited = false;
let tabsEdited = false;
let savedAlias;
let draft;
let resumed = null;

// Chrome can close the popup before permissions.request resolves. Restore
// only a recent alias, never the requested mode or the intent to connect.
chrome.storage.session.get("permissionDraft").then(result => {
  if (generation) return;
  draft = result.permissionDraft;
  if (state) {
    restoreAlias();
    showNext();
  }
}).catch(() => {});

function restoreAlias() {
  if (!draft || savedAlias == null) return;
  const age = Date.now() - draft.time;
  if (state === "offline" && !aliasEdited && draft.previous === savedAlias &&
      age >= 0 && age < 300_000 && validName(draft.alias)) {
    alias.value = draft.alias;
    validate();
    resumed = draft;
  }
  draft = null;
}

function showNext() {
  const value = access.dataset.state;
  let text = "";
  if (state === "offline") {
    if (tabs.checked && value !== "granted") {
      text = "点击连接申请权限。若面板关闭，请重新打开并确认连接。";
    } else if (value === "unknown") {
      text = "权限未核实。未勾选时连接会尝试撤销已有的标签页与分组权限。";
    } else if (!tabs.checked && ["granted", "partial"].includes(value)) {
      text = "点击连接才会撤销标签页与分组权限。";
    } else if (resumed && value === "granted") {
      text = "已授权，请确认别名并点击连接桌面端。";
    } else if (resumed && value === "none") {
      text = "未授权。可重新勾选申请，或只连接窗口与代理。";
    }
  }
  byId("next").textContent = text;
}

function validate() {
  const length = [...alias.value.trim()].length;
  byId("count").textContent = length + " / 24";
  byId("count").toggleAttribute("data-exceeded", length > 24);
  alias.setCustomValidity(validName(alias.value) ? "" : messages.alias);
}

function showConnection(next) {
  byId("status").textContent = { offline: "未连接", connecting: "正在连接", connected: "已连接" }[next];
  byId("status").dataset.state = next;
  alias.disabled = tabs.disabled = next !== "offline";
  connect.disabled = false;
  connect.textContent = { offline: "连接桌面端", connecting: "取消连接", connected: "断开连接" }[next];
}

function showAccess(value = "unknown") {
  access.dataset.state = value;
  const label = accessLabels[value] ?? accessLabels.unknown;
  if (access.textContent !== label) access.textContent = label;
}

function render(data) {
  if (state !== data.state) {
    aliasEdited = tabsEdited = false;
    resumed = null;
    if (data.state !== "offline") problem = "";
  }
  savedAlias = data.alias;
  if (resumed && savedAlias != null && savedAlias !== resumed.previous) resumed = null;
  if (!aliasEdited && !resumed && data.alias != null) {
    alias.value = data.alias;
    validate();
  }
  if (!tabsEdited && data.tabsEnabled != null) tabs.checked = data.tabsEnabled;
  showAccess(data.tabAccess);
  state = data.state;
  restoreAlias();
  showNext();
  showConnection(state);
  const { mode, port, control } = data.proxy ?? {};
  byId("mode").textContent = {
    local: "127.0.0.1:" + port, direct: "Chrome 直连",
    external: "其他代理配置", system: "跟随系统",
  }[mode] ?? "无法读取代理";
  byId("control").textContent = controls[control] ?? "";
  byId("hint").textContent = hints[control] ?? "请稍后再核对 Chrome 的代理设置。";
  release.textContent = control === "other" ? "清除旧设置" : "交还控制";
  canRelease = control === "ours" || control === "other";
  const code = problem || data.notice;
  if (code === "permission" && state !== "offline") {
    notice.textContent = "请核对 Chrome 的标签页与分组权限。更改模式前请先断开或取消连接。";
  } else if (code === "permission" && !tabs.checked && ["granted", "partial"].includes(data.tabAccess)) {
    notice.textContent = "扩展仍有权限。保持未勾选并点击连接以重试撤销。";
  } else {
    notice.textContent = messages[code] ?? "";
  }
  notice.toggleAttribute("data-success", !problem && data.notice === "released");
}

async function update(action = "status") {
  if (busy && !(["permission", "connect"].includes(busy) && action === "disconnect")) return;
  if (releasing && action === "release") return;
  // Polling can continue during a clear. A new user action supersedes its
  // response, but the release button stays disabled until the write finishes.
  const current = action === "status" ? generation : ++generation;
  const poll = ++latestPoll;
  const stale = () => current !== generation || (action === "status" && poll !== latestPoll);
  // No connect request has left this popup while Chrome is asking for access.
  const request = { action: busy === "permission" ? "status" : action };
  if (action !== "status") {
    if (action === "release") releasing = true;
    else {
      busy = action;
      connect.disabled = true;
    }
    problem = "";
    notice.textContent = "";
    release.disabled = true;
  }
  try {
    if (action === "connect" || action === "disconnect") {
      draft = null;
      if (resumed) aliasEdited = true;
      resumed = null;
      byId("next").textContent = "";
      if (action === "connect" && tabs.checked && access.dataset.state !== "granted" &&
          savedAlias != null && validName(alias.value)) {
        // Don't await storage here. The request must stay in the submit gesture.
        const permissionDraft = { alias: alias.value.trim(), previous: savedAlias, time: Date.now() };
        chrome.storage.session.set({ permissionDraft }).catch(() => {});
      } else {
        chrome.storage.session.remove("permissionDraft").catch(() => {});
      }
    }
    if (action === "connect") {
      request.alias = alias.value.trim();
      request.tabsEnabled = tabs.checked;
      showConnection("connecting");
      if (request.tabsEnabled) {
        busy = "permission";
        const granted = await chrome.permissions.request(tabPermissions).catch(() => false);
        if (stale()) return;
        chrome.storage.session.remove("permissionDraft").catch(() => {});
        if (granted) busy = "connect";
        else problem = "permission";
      }
    }
    let data = await chrome.runtime.sendMessage(problem ? { action: "status" } : request);
    if (stale()) return;
    if (data?.error && action !== "status") {
      problem = data.error;
      data = await chrome.runtime.sendMessage({ action: "status" });
      if (stale()) return;
    }
    if (!data?.state) throw new Error();
    render(data);
  } catch {
    if (stale()) return;
    showAccess();
    showNext();
    if (state) showConnection(state);
    notice.textContent = messages[problem] ?? messages.failed;
    notice.removeAttribute("data-success");
  } finally {
    if (action === "release") releasing = false;
    if (current === generation && action !== "status") {
      busy = "";
      ++latestPoll;
    }
    release.disabled = releasing || !!busy || !canRelease;
  }
}

alias.addEventListener("input", () => {
  aliasEdited = true;
  resumed = null;
  showNext();
  validate();
});
tabs.addEventListener("change", () => {
  tabsEdited = true;
  showNext();
});
document.querySelector("form").addEventListener("submit", event => {
  event.preventDefault();
  update(state === "offline" && !busy ? "connect" : "disconnect");
});
release.addEventListener("click", () => update("release"));
update();
setInterval(() => update(), 1500);
