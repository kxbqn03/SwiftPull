const DEFAULT_CFG = {
  enabled: true,
  endpoint: "http://127.0.0.1:16888/api/v1/tasks",
  minSizeMb: 20
};

let currentTab = null;
let currentEndpoint = DEFAULT_CFG.endpoint;

function setStatus(msg, isError = false) {
  const el = document.getElementById("status");
  el.textContent = msg;
  el.className = isError ? "err" : "";
}

function fmtBytes(b) {
  if (!b || b <= 0) return "0 B";
  const mb = b / (1024 * 1024);
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  if (b >= 1024) return `${(b / 1024).toFixed(0)} KB`;
  return `${b} B`;
}

function getBaseUrl(endpoint) {
  try {
    const u = new URL(endpoint || DEFAULT_CFG.endpoint);
    return `${u.protocol}//${u.host}`;
  } catch (_) {
    return "http://127.0.0.1:16888";
  }
}

async function checkHealth(endpoint) {
  const pill = document.getElementById("connPill");
  try {
    const resp = await fetch(`${getBaseUrl(endpoint)}/health`, { method: "GET" });
    if (resp.ok) {
      pill.textContent = "● 已连接 SwiftPull";
      pill.className = "pill ok";
      return true;
    }
  } catch (_) {}
  pill.textContent = "● 未启动 SwiftPull";
  pill.className = "pill err";
  return false;
}

async function refreshRecentTasks(endpoint) {
  const box = document.getElementById("taskList");
  try {
    const resp = await fetch(`${getBaseUrl(endpoint)}/api/v1/tasks`);
    if (!resp.ok) return;
    const json = await resp.json();
    const list = (json.data || []).slice(0, 3);
    if (!list.length) {
      box.innerHTML = `<div class="hint" style="margin-top:0;">暂无下载任务</div>`;
      return;
    }
    box.innerHTML = "";
    for (const t of list) {
      const dl = t.progress?.downloaded || 0;
      const tot = t.meta?.res?.size || 0;
      const spd = t.progress?.speed || 0;
      const pct = tot > 0 ? Math.min(100, Math.round((dl / tot) * 100)) : (t.status === "已完成" ? 100 : 0);
      const item = document.createElement("div");
      item.className = "task-item";
      item.innerHTML =
        `<div class="task-top"><span class="task-name"></span><span style="flex-shrink:0;color:${t.status === "已完成" ? "#4ade80" : "#38bdf8"}"></span></div>` +
        `<div class="bar-bg"><div class="bar-fg" style="width:${pct}%"></div></div>` +
        `<div class="task-meta"><span></span><span></span></div>`;
      item.querySelector(".task-name").textContent = t.name || t.id;
      item.querySelectorAll(".task-top span")[1].textContent = `${t.status} ${pct}%`;
      item.querySelectorAll(".task-meta span")[0].textContent = tot > 0 ? `${fmtBytes(dl)} / ${fmtBytes(tot)}` : fmtBytes(dl);
      item.querySelectorAll(".task-meta span")[1].textContent = spd > 0 ? `${fmtBytes(spd)}/s` : "";
      box.appendChild(item);
    }
  } catch (_) {}
}

async function pushTask(url, title, mode = "video") {
  const cfg = await chrome.storage.local.get(DEFAULT_CFG);
  const endpoint = cfg.endpoint || DEFAULT_CFG.endpoint;
  let cookieHeader = "";
  try {
    if (url.startsWith("http://") || url.startsWith("https://")) {
      const cookies = await chrome.cookies.getAll({ url });
      cookieHeader = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    }
  } catch (_) {}

  const headers = { "User-Agent": navigator.userAgent };
  if (currentTab?.url) headers["Referer"] = currentTab.url;
  if (cookieHeader) headers["Cookie"] = cookieHeader;
  if (mode === "audio") headers["x-swiftpull-media-mode"] = "audio";

  const resp = await fetch(endpoint, {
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
  refreshRecentTasks(endpoint);
  return json;
}

function cleanPageTitle(raw) {
  return (raw || "")
    .replace(/\s*[-|_]\s*(哔哩哔哩|bilibili|YouTube|抖音).*$/i, "")
    .trim();
}

chrome.storage.local.get(DEFAULT_CFG, (cfg) => {
  currentEndpoint = cfg.endpoint || DEFAULT_CFG.endpoint;
  document.getElementById("enabled").checked = !!cfg.enabled;
  document.getElementById("endpoint").value = currentEndpoint;
  document.getElementById("minSizeMb").value = cfg.minSizeMb;
  checkHealth(currentEndpoint);
  refreshRecentTasks(currentEndpoint);
  setInterval(() => refreshRecentTasks(currentEndpoint), 1500);
});

chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
  currentTab = tabs?.[0] || null;
  const titleEl = document.getElementById("pageTitle");
  const urlEl = document.getElementById("pageUrl");
  if (currentTab?.url && /^https?:\/\//i.test(currentTab.url)) {
    titleEl.textContent = cleanPageTitle(currentTab.title) || currentTab.url;
    urlEl.textContent = currentTab.url;
  } else {
    titleEl.textContent = "当前不是普通网页标签";
    urlEl.textContent = currentTab?.url || "";
    document.getElementById("dlVideo").disabled = true;
    document.getElementById("dlAudio").disabled = true;
  }
});

document.getElementById("enabled").addEventListener("change", (e) => {
  chrome.storage.local.set({ enabled: e.target.checked }, () => {
    setStatus(e.target.checked ? "已开启大文件自动接管" : "已暂停大文件自动接管");
  });
});

document.getElementById("dlVideo").addEventListener("click", async () => {
  if (!currentTab?.url) return;
  setStatus("正在推送视频到 SwiftPull...");
  try {
    await pushTask(currentTab.url, cleanPageTitle(currentTab.title), "video");
    setStatus("已推送！SwiftPull 桌面窗口已自动唤起");
  } catch (e) {
    setStatus(`推送失败（请确认 SwiftPull 已启动）: ${e.message}`, true);
  }
});

document.getElementById("dlAudio").addEventListener("click", async () => {
  if (!currentTab?.url) return;
  setStatus("正在推送 MP3 音频提取任务...");
  try {
    await pushTask(currentTab.url, cleanPageTitle(currentTab.title), "audio");
    setStatus("已推送 MP3 任务！SwiftPull 窗口已唤起");
  } catch (e) {
    setStatus(`推送失败（请确认 SwiftPull 已启动）: ${e.message}`, true);
  }
});

document.getElementById("sendManual").addEventListener("click", async () => {
  const input = document.getElementById("manualUrl");
  const raw = input.value.trim();
  if (!raw) {
    setStatus("请先粘贴下载链接或抖音口令", true);
    return;
  }
  setStatus("正在推送至 SwiftPull...");
  try {
    await pushTask(raw, "", "video");
    input.value = "";
    setStatus("已推送至 SwiftPull「下载任务」！");
  } catch (e) {
    setStatus(`推送失败: ${e.message}`, true);
  }
});

document.getElementById("save").addEventListener("click", () => {
  const next = {
    enabled: document.getElementById("enabled").checked,
    endpoint: document.getElementById("endpoint").value.trim() || DEFAULT_CFG.endpoint,
    minSizeMb: Math.max(0, parseInt(document.getElementById("minSizeMb").value, 10) || 0)
  };
  currentEndpoint = next.endpoint;
  chrome.storage.local.set(next, () => {
    setStatus("配置已保存，立即生效");
    checkHealth(next.endpoint);
    refreshRecentTasks(next.endpoint);
  });
});
