const DEFAULT_CFG = {
  enabled: true,
  endpoint: "http://127.0.0.1:16888/api/v1/tasks",
  minSizeMb: 20
};

chrome.storage.local.get(DEFAULT_CFG, (cfg) => {
  document.getElementById("enabled").checked = !!cfg.enabled;
  document.getElementById("endpoint").value = cfg.endpoint;
  document.getElementById("minSizeMb").value = cfg.minSizeMb;
});

document.getElementById("save").addEventListener("click", () => {
  const next = {
    enabled: document.getElementById("enabled").checked,
    endpoint: document.getElementById("endpoint").value.trim() || DEFAULT_CFG.endpoint,
    minSizeMb: Math.max(0, parseInt(document.getElementById("minSizeMb").value, 10) || 0)
  };
  chrome.storage.local.set(next, () => {
    document.getElementById("status").textContent = "已保存，立即生效";
  });
});
