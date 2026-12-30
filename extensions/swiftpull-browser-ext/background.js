const DEFAULT_CFG = {
  enabled: true,
  endpoint: "http://127.0.0.1:16888/api/v1/tasks",
  minSizeMb: 20
};

async function getCfg() {
  const data = await chrome.storage.local.get(DEFAULT_CFG);
  return { ...DEFAULT_CFG, ...data };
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

  const resp = await fetch(cfg.endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      req: { url, extra: { header: headers } },
      opt: { name: title || "" }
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
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icon-128.png",
        title: "SwiftPull 已接管下载",
        message: "链接已推送至本地 SwiftPull「下载任务」"
      });
    } else if (info.menuItemId === "swp-dl-page-video") {
      await sendToSwiftPull({ url: pageUrl, title: pageTitle, referrer: pageUrl, mode: "video" });
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icon-128.png",
        title: "SwiftPull 正在下载视频",
        message: `${pageTitle || pageUrl} 已加入「下载任务」`
      });
    } else if (info.menuItemId === "swp-dl-page-audio") {
      await sendToSwiftPull({ url: pageUrl, title: pageTitle, referrer: pageUrl, mode: "audio" });
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icon-128.png",
        title: "SwiftPull 正在提取 MP3",
        message: `${pageTitle || pageUrl} 已加入「下载任务」`
      });
    }
  } catch (e) {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "icon-128.png",
      title: "连接 SwiftPull 失败",
      message: "请确认桌面端 SwiftPull 正在运行（端口 16888）"
    });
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
      await sendToSwiftPull({
        url,
        title: item.filename || "",
        referrer: item.referrer || ""
      });
      chrome.downloads.cancel(item.id, () => {
        chrome.downloads.erase({ id: item.id });
      });
      chrome.notifications.create({
        type: "basic",
        iconUrl: "icon-128.png",
        title: "SwiftPull 自动接管加速",
        message: `${item.filename || "文件"} 已转交本地 SwiftPull 多线程下载`
      });
      return;
    } catch (_) {}
    suggest();
  })();
  return true;
});
