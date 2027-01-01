// Explicit user action only. No webRequest, cookies, history or interception.
const HOST = "com.faylink.browser";
const MENU = "faylink-send-link";

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: MENU,
      title: "Proposer ce lien à Faylink",
      contexts: ["link"],
      targetUrlPatterns: ["http://*/*", "https://*/*"]
    });
  });
});

chrome.contextMenus.onClicked.addListener((info) => {
  if (info.menuItemId !== MENU || !info.linkUrl) return;
  let url;
  try {
    url = new URL(info.linkUrl);
    if (!["http:", "https:"].includes(url.protocol) || url.username ||
        url.password || url.href.includes("?") || url.href.includes("#")) throw Error();
    if (new TextEncoder().encode(url.href).length > 4096) throw Error();
  } catch {
    notify("Ce lien n'est pas un lien direct compatible. Le navigateur reste disponible.");
    return;
  }
  chrome.runtime.sendNativeMessage(HOST, {url: url.href}, (reply) => {
    const error = chrome.runtime.lastError;
    notify(!error && reply?.ok
      ? "Lien proposé. Ouvrez Faylink et choisissez « Lien navigateur » pour le confirmer."
      : "Faylink indisponible ou boîte de réception occupée. Aucun téléchargement intercepté.");
  });
});

function notify(message) {
  chrome.notifications.create({type: "basic", iconUrl: "icon.png", title: "Faylink", message});
}
