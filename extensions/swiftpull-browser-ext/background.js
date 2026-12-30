const DEFAULT_CFG = {
  enabled: true,
  endpoint: "http://127.0.0.1:16888/api/v1/tasks",
  minSizeMb: 20
};

async function getCfg() {
  const data = await chrome.storage.local.get(DEFAULT_CFG);
  return { ...DEFAULT_CFG, ...data };
}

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
      let cookieHeader = "";
      try {
        const cookies = await chrome.cookies.getAll({ url });
        cookieHeader = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
      } catch (_) {}

      const headers = {
        "User-Agent": navigator.userAgent
      };
      if (item.referrer) headers["Referer"] = item.referrer;
      if (cookieHeader) headers["Cookie"] = cookieHeader;

      const resp = await fetch(cfg.endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          req: { url, extra: { header: headers } },
          opt: { name: item.filename || "" }
        })
      });
      const json = await resp.json();
      if (resp.ok && json.code === 0) {
        chrome.downloads.cancel(item.id, () => {
          chrome.downloads.erase({ id: item.id });
        });
        return;
      }
    } catch (_) {}
    suggest();
  })();
  return true;
});
