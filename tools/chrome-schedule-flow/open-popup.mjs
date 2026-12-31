import "./background.js";
import { base } from "./settings.mjs";

chrome.runtime.onInstalled.addListener(async () => {
  // Wait for the owned startup tab. Otherwise its late navigation can hide
  // the popup and suspend its timers while the desktop waits for a reconnect.
  for (let n = 0; n < 100; n++) {
    const pages = await chrome.tabs.query({});
    const first = pages[0];
    if (pages.length === 1 && (first.url === base + "0" || first.pendingUrl === base + "0")) {
      await chrome.tabs.create({
        windowId: first.windowId, active: true, url: chrome.runtime.getURL("popup.html"),
      });
      await chrome.tabs.remove(first.id);
      return;
    }
    await new Promise(resolve => setTimeout(resolve, 80));
  }
  await fetch(base + "report", { method: "POST", body: JSON.stringify({ failure: "popup startup" }) });
});
