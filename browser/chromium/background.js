// No interception, cookie access, history lookup or download cancellation.
const HOST = "com.faylink.browser";
const MENU = "faylink-send-link";
let pending = false;

function directUrl(value) {
  try {
    const url = new URL(value);
    if (!["http:", "https:"].includes(url.protocol) || url.username ||
        url.password || url.href.includes("?") || url.href.includes("#") ||
        new TextEncoder().encode(url.href).length > 4096) return null;
    return url.href;
  } catch {
    return null;
  }
}

function propose(url, manual) {
  if (pending) {
    if (manual) notify("Une proposition est déjà en cours.");
    return;
  }
  pending = true;
  try {
    chrome.runtime.sendNativeMessage(HOST, {url}, (reply) => {
      pending = false;
      const error = chrome.runtime.lastError;
      if (!error && reply?.ok) {
        notify("Lien proposé. Confirmez-le dans Faylink. Le téléchargement du navigateur reste inchangé.");
      } else if (manual) {
        notify("Faylink indisponible ou boîte de réception occupée. Aucun téléchargement intercepté.");
      }
    });
  } catch {
    pending = false;
    if (manual) notify("Faylink indisponible.");
  }
}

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

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId !== MENU || !info.linkUrl || tab?.incognito) return;
  const url = directUrl(info.linkUrl);
  if (!url) {
    notify("Ce lien n'est pas un lien direct compatible. Le navigateur reste disponible.");
    return;
  }
  propose(url, true);
});

function onDownload(item) {
  // Do not offer incognito, other extensions' downloads, suspicious entries
  // or already redirected links. Never pause/cancel the browser's download.
  if (!item || item.incognito || item.byExtensionId || item.danger !== "safe" ||
      item.state !== "in_progress" || (item.finalUrl && item.finalUrl !== item.url)) return;
  const url = directUrl(item.url);
  if (!url) return;
  // Permission can be removed even while an event was already queued.
  chrome.permissions.contains({permissions: ["downloads"]}, (granted) => {
    if (granted) propose(url, false);
  });
}

function attachDownloadListener() {
  const event = chrome.downloads?.onCreated;
  if (event && !event.hasListener(onDownload)) event.addListener(onDownload);
}

// Register synchronously when the optional permission is already granted
// so a suspended MV3 worker can receive events after it is awakened.
attachDownloadListener();
chrome.permissions.onAdded.addListener(attachDownloadListener);
chrome.permissions.onRemoved.addListener(() => {
  chrome.downloads?.onCreated?.removeListener(onDownload);
});

function notify(message) {
  chrome.notifications.create({type: "basic", iconUrl: "icon.png", title: "Faylink", message});
}
