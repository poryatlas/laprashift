import { tabPermissions, validName } from "./profile.mjs";

const byId = id => document.getElementById(id);
const alias = byId("alias");
const tabs = byId("tabs");
const connect = byId("connect");
const release = byId("release");
const notice = byId("notice");
const messages = {
  offline: "连接已断开。请确认桌面端已运行并已注册本机消息主机，再手动连接。",
  alias: "请输入 1 至 24 个字符的别名，不能包含控制字符。",
  permission: "标签页权限不可用。请重新授权，或取消勾选后只管理窗口与代理。",
  limit: "暂时无法连接。此资料最多支持 32 个普通窗口和 500 个标签页。",
  protocol: "通信协议不匹配，请核对桌面端和扩展版本。",
  storage: "无法读取本资料的保护规则或整理历史。请检查扩展存储，暂时可取消标签授权只管理窗口与代理。",
  busy: "这份资料正在连接中。",
  blocked: "代理由其他扩展或策略控制，无法更改。",
  verify: "未能核实代理设置，请检查 Chrome 中的当前状态。",
  released: "已交还控制，请用新请求核对实际连接。",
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
  available: "安装和连接时不会切换代理。所有普通窗口共享设置，请在桌面端切换。",
  other: "为避免冲突，LapraShift 不会接管。请先暂停其他扩展对代理的控制。",
  policy: "当前设置无法由 LapraShift 更改。",
};

let state;
let problem;
let generation = 0;
let busy = false;

function validate() {
  const length = [...alias.value.trim()].length;
  byId("count").textContent = length + " / 24";
  byId("count").toggleAttribute("data-exceeded", length > 24);
  alias.setCustomValidity(validName(alias.value) ? "" : messages.alias);
}

function render(data) {
  if (!state || data.state !== "offline" || state !== data.state) {
    alias.value = data.alias;
    tabs.checked = data.tabsEnabled;
    validate();
  }
  state = data.state;
  byId("status").textContent = { offline: "未连接", connecting: "正在连接", connected: "已连接" }[state];
  byId("status").dataset.state = state;
  alias.disabled = tabs.disabled = state !== "offline";
  connect.disabled = false;
  connect.textContent = { offline: "连接桌面端", connecting: "取消连接", connected: "断开连接" }[state];
  const { mode, port, control } = data.proxy;
  byId("mode").textContent = {
    local: "127.0.0.1:" + port, direct: "Chrome 直连",
    external: "其他代理配置", system: "跟随系统",
  }[mode];
  byId("control").textContent = controls[control];
  byId("hint").textContent = hints[control];
  release.disabled = control !== "ours";
  notice.textContent = messages[problem || data.notice] ?? "";
  notice.toggleAttribute("data-success", !problem && data.notice === "released");
}

async function update(action = "status") {
  if (busy) return;
  const current = ++generation;
  const request = { action };
  if (action !== "status") {
    busy = true;
    problem = "";
    connect.disabled = release.disabled = true;
  }
  try {
    if (action === "connect") {
      request.alias = alias.value.trim();
      request.tabsEnabled = tabs.checked;
      if (tabs.checked && !await chrome.permissions.request(tabPermissions)) problem = "permission";
    }
    const data = await chrome.runtime.sendMessage(problem ? { action: "status" } : request);
    if (generation !== current) return;
    if (data.error) {
      problem = data.error;
      render(await chrome.runtime.sendMessage({ action: "status" }));
    } else {
      render(data);
    }
  } catch {
    notice.textContent = messages.failed;
    notice.removeAttribute("data-success");
  } finally {
    if (current === generation) busy = false;
  }
}

alias.addEventListener("input", validate);
document.querySelector("form").addEventListener("submit", event => {
  event.preventDefault();
  update(state === "offline" ? "connect" : "disconnect");
});
release.addEventListener("click", () => update("release"));
update();
setInterval(() => update(), 1500);
