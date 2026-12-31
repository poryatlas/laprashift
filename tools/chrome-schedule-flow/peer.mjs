// A second, separately installed extension. It has no native or tabs access.
import settings from "./settings.mjs";

const signal = key => fetch(settings.base + key, { method: "POST" });
async function waitFor(key) {
  for (let i = 0; i < 240; i++) {
    if ((await (await fetch(settings.base + "signals")).json()).includes(key)) return;
    await new Promise(resolve => setTimeout(resolve, 100));
  }
  throw Error("peer timeout");
}
async function checkOwner() {
  const { value, levelOfControl } = await chrome.proxy.settings.get({ incognito: false });
  if (levelOfControl !== "controlled_by_this_extension" ||
      value.rules?.singleProxy?.port !== settings.port) throw Error("peer lost proxy");
}

chrome.runtime.onInstalled.addListener(async () => {
  const scope = "regular_only";
  try {
    const singleProxy = { scheme: "http", host: "127.0.0.1", port: settings.port };
    for (const [take, owns, check, done] of [
      ["race", "covered", "restore", "uncovered"],
      ["take", "controlled", "cleared", "released"],
    ]) {
      await waitFor(take);
      await chrome.proxy.settings.set({ scope, value: { mode: "fixed_servers", rules: { singleProxy } } });
      await checkOwner();
      await signal(owns);
      await waitFor(check);
      await checkOwner();
      await chrome.proxy.settings.clear({ scope });
      await signal(done);
    }
  } catch {
    await signal("peerFailed");
  }
});
