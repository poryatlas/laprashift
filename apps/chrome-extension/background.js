import { createBridge } from "./bridge.mjs";

const handlePopup = createBridge(chrome);
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html")) return;
  handlePopup(message).then(sendResponse);
  return true;
});
