const DEFAULT_CFG = {
  enabled: true,
  endpoint: "http://127.0.0.1:16888/api/v1/tasks",
  minSizeMb: 20
};

async function getCfg() {
  const data = await chrome.storage.local.get(DEFAULT_CFG);
  return { ...DEFAULT_CFG, ...data };
}

function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return "";
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  return `${(bytes / 1024).toFixed(0)} KB`;
}

function flashBadge(text = "↓", color = "#0ea5e9") {
  try {
    chrome.action.setBadgeText({ text });
    chrome.action.setBadgeBackgroundColor({ color });
    setTimeout(() => {
      chrome.action.setBadgeText({ text: "" });
    }, 5000);
  } catch (_) {}
}

async function showInPageToast(title, detail, isError = false) {
  try {
    const tabs = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    const tab = tabs?.[0];
    if (!tab?.id || !tab.url || !/^https?:\/\//i.test(tab.url)) return;
    await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      args: [title, detail, isError],
      func: (t, d, err) => {
        const prev = document.getElementById("__swiftpull_toast__");
        if (prev) prev.remove();
        const el = document.createElement("div");
        el.id = "__swiftpull_toast__";
        el.style.cssText = [
          "position:fixed",
          "top:20px",
          "right:20px",
          "z-index:2147483647",
          "max-width:360px",
          "padding:14px 16px",
          "border-radius:14px",
          "font-family:'Microsoft YaHei UI',system-ui,sans-serif",
          "color:#f8fafc",
          err
            ? "background:rgba(127,29,29,0.92);border:1px solid rgba(248,113,113,0.45);"
            : "background:rgba(11,17,32,0.88);border:1px solid rgba(56,189,248,0.45);",
          "backdrop-filter:blur(16px)",
          "box-shadow:0 12px 36px rgba(0,0,0,0.45)",
          "transition:opacity 0.25s ease,transform 0.25s ease",
          "transform:translateY(-8px)",
          "opacity:0"
        ].join(";");
        el.innerHTML =
          `<div style="display:flex;align-items:center;justify-content:space-between;gap:12px;margin-bottom:4px;">` +
          `<div style="font-size:13.5px;font-weight:700;color:${err ? "#fca5a5" : "#38bdf8"};"></div>` +
          `<span style="cursor:pointer;font-size:14px;color:#94a3b8;line-height:1;" id="__swp_close__">×</span>` +
          `</div>` +
          `<div id="__swp_detail__" style="font-size:12px;color:#e2e8f0;line-height:1.45;word-break:break-all;"></div>`;
        el.querySelector("div > div").textContent = t;
        el.querySelector("#__swp_detail__").textContent = d;
        el.querySelector("#__swp_close__").onclick = () => el.remove();
        document.documentElement.appendChild(el);
        requestAnimationFrame(() => {
          el.style.opacity = "1";
          el.style.transform = "translateY(0)";
        });
        setTimeout(() => {
          el.style.opacity = "0";
          el.style.transform = "translateY(-8px)";
          setTimeout(() => el.remove(), 260);
        }, 4800);
      }
    });
  } catch (_) {}
}

async function sendToSwiftPull({ url, title = "", referrer = "", mode = "video" }) {
  const cfg = await getCfg();
  let cookieHeader = "";
  try {
    const cookies = await chrome.cookies.getAll({ url });
    cookieHeader = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch (_) {}

  const headers = {
    "User-Agent": navigator.userAgent
  };
  if (referrer) headers["Referer"] = referrer;
  if (cookieHeader) headers["Cookie"] = cookieHeader;
  if (mode === "audio") headers["x-swiftpull-media-mode"] = "audio";

  const cleanName = (title || "").split(/[\\/]/).pop() || "";
  const resp = await fetch(cfg.endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      req: { url, extra: { header: headers } },
      opt: { name: cleanName }
    })
  });
  const json = await resp.json();
  if (!resp.ok || json.code !== 0) {
    throw new Error(json.msg || `HTTP ${resp.status}`);
  }
  return json;
}

function registerContextMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "swp-dl-link",
      title: "使用 SwiftPull 多线程下载此链接",
      contexts: ["link", "video", "audio", "image"]
    });
    chrome.contextMenus.create({
      id: "swp-dl-page-video",
      title: "使用 SwiftPull 下载当前页视频 (1080P)",
      contexts: ["page"]
    });
    chrome.contextMenus.create({
      id: "swp-dl-page-audio",
      title: "使用 SwiftPull 仅提取当前页 MP3 音频",
      contexts: ["page"]
    });
  });
}

chrome.runtime.onInstalled.addListener(registerContextMenus);
chrome.runtime.onStartup.addListener(registerContextMenus);

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const pageUrl = tab?.url || info.pageUrl || "";
  const pageTitle = (tab?.title || "").replace(/\s*[-|_]\s*(哔哩哔哩|bilibili|YouTube|抖音).*$/i, "").trim();
  try {
    if (info.menuItemId === "swp-dl-link") {
      const target = info.linkUrl || info.srcUrl || "";
      if (!target) return;
      await sendToSwiftPull({ url: target, referrer: pageUrl });
      flashBadge("↓", "#22c55e");
      await showInPageToast("SwiftPull 已接管下载", "链接已推送至本地 SwiftPull 多线程引擎，桌面窗口已自动唤起");
    } else if (info.menuItemId === "swp-dl-page-video") {
      await sendToSwiftPull({ url: pageUrl, title: pageTitle, referrer: pageUrl, mode: "video" });
      flashBadge("↓", "#22c55e");
      await showInPageToast("SwiftPull 正在下载视频 (1080P)", `${pageTitle || pageUrl} 已加入「下载任务」`);
    } else if (info.menuItemId === "swp-dl-page-audio") {
      await sendToSwiftPull({ url: pageUrl, title: pageTitle, referrer: pageUrl, mode: "audio" });
      flashBadge("MP3", "#0ea5e9");
      await showInPageToast("SwiftPull 正在提取 MP3", `${pageTitle || pageUrl} 已加入「下载任务」`);
    }
  } catch (e) {
    flashBadge("!", "#ef4444");
    await showInPageToast("连接 SwiftPull 失败", "请确认桌面端 SwiftPull 正在运行（端口 16888）", true);
  }
});

chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  (async () => {
    const cfg = await getCfg();
    const url = item.finalUrl || item.url || "";
    const minBytes = (cfg.minSizeMb || 20) * 1024 * 1024;
    if (
      !cfg.enabled ||
      !(url.startsWith("http://") || url.startsWith("https://")) ||
      (item.fileSize > 0 && item.fileSize < minBytes)
    ) {
      suggest();
      return;
    }
    try {
      const cleanName = (item.filename || "").split(/[\\/]/).pop() || "下载文件";
      await sendToSwiftPull({
        url,
        title: cleanName,
        referrer: item.referrer || ""
      });
      chrome.downloads.cancel(item.id, () => {
        chrome.downloads.erase({ id: item.id });
      });
      flashBadge("↓", "#22c55e");
      const sz = formatBytes(item.fileSize);
      const detail = `${cleanName}${sz ? ` (${sz})` : ""} 已转交本地 SwiftPull 多线程高速下载，桌面窗口已自动唤起！`;
      await showInPageToast("SwiftPull 已接管高速下载", detail);
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icon-128.png",
        title: "SwiftPull 自动接管加速",
        message: detail
      });
      return;
    } catch (_) {}
    suggest();
  })();
  return true;
});
