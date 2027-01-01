const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const {TextEncoder} = require("node:util");
const {test} = require("node:test");

function event() {
  const listeners = new Set();
  return {addListener: fn => listeners.add(fn), removeListener: fn => listeners.delete(fn),
    hasListener: fn => listeners.has(fn), fire: (...args) => [...listeners].forEach(fn => fn(...args)),
    size: () => listeners.size};
}
function setup() {
  const created = event(), added = event(), removed = event(), clicked = event();
  const sent = [], notices = [];
  let granted = false, callback;
  const chrome = {
    runtime: {onInstalled: event(), sendNativeMessage: (host, body, cb) => {sent.push([host, body.url]); callback = cb;}},
    contextMenus: {onClicked: clicked, removeAll: cb => cb(), create: () => {}},
    permissions: {onAdded: added, onRemoved: removed, contains: (_, cb) => cb(granted)},
    notifications: {create: notice => notices.push(notice.message)}
  };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "../../browser/chromium/background.js"), "utf8"), {chrome, URL, TextEncoder});
  return {sent, notices, created, clicked, chrome,
    enable: () => {granted = true; chrome.downloads = {onCreated: created}; added.fire({permissions: ["downloads"]});},
    disable: () => {granted = false; removed.fire({permissions: ["downloads"]}); delete chrome.downloads;},
    reply: value => callback(value)};
}
const item = {url: "https://example.org/file.zip", finalUrl: "https://example.org/file.zip",
  danger: "safe", state: "in_progress", incognito: false};
test("automatic suggestions require opt-in and leave browser untouched", () => {
  const s = setup();
  s.created.fire(item);
  assert.equal(s.sent.length, 0);
  s.enable(); s.enable();
  assert.equal(s.created.size(), 1);
  s.created.fire(item); s.created.fire(item);
  assert.deepEqual(s.sent, [["com.faylink.browser", item.url]]);
  s.reply({ok: true});
  assert.equal(s.notices.length, 1);
  s.disable();
  s.created.fire(item);
  assert.equal(s.sent.length, 1);
});
test("reject private, redirected, unsafe, unsupported and secret-bearing items", () => {
  const s = setup(); s.enable();
  for (const invalid of [{incognito: true}, {danger: "dangerous"}, {byExtensionId: "other"},
    {state: "complete"}, {finalUrl: "https://other.example/file"}, {finalUrl: "", url: "https://example.org/?token=secret"},
    {finalUrl: "", url: "blob:https://example.org/z"}]) s.created.fire({...item, ...invalid});
  assert.equal(s.sent.length, 0);
});
test("manual context menu remains usable without optional permission", () => {
  const s = setup();
  s.clicked.fire({menuItemId: "faylink-send-link", linkUrl: item.url}, {incognito: true});
  s.clicked.fire({menuItemId: "faylink-send-link", linkUrl: item.url}, {});
  assert.equal(s.sent.length, 1);
  s.reply({ok: false});
  assert.equal(s.notices.length, 1);
});
