(() => {
  const REPO = "CosmicTaco22/SekhmetX";
  const FALLBACK_VERSION = "0.9.47";
  const RELEASES_BASE = `https://github.com/${REPO}/releases`;

  let currentPublishedAt = null;
  let detectedPlatform = null;

  function tr(key, fallback) {
    if (window.SekhmetI18n && typeof window.SekhmetI18n.t === "function") {
      const val = window.SekhmetI18n.t(key);
      if (val) return val;
    }
    return fallback;
  }

  function currentLocale() {
    if (window.SekhmetI18n && typeof window.SekhmetI18n.locale === "function") {
      return window.SekhmetI18n.locale();
    }
    return "en-US";
  }

  function detectPlatform() {
    const ua = navigator.userAgent || "";
    const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "";
    const combined = `${ua} ${platform}`.toLowerCase();

    if (combined.includes("mac")) {
      return {
        id: "macos-arm64",
        labelKey: "dl_btn_macos",
        fallbackLabel: "Download for macOS (Apple Silicon)",
        suffix: "macos-arm64-app.zip",
      };
    }
    if (combined.includes("win")) {
      const isArm = combined.includes("arm64") || combined.includes("aarch64");
      return isArm
        ? {
            id: "windows-arm64",
            labelKey: "dl_btn_win_arm64",
            fallbackLabel: "Download for Windows (ARM64)",
            suffix: "windows-arm64-setup.exe",
          }
        : {
            id: "windows-x86_64",
            labelKey: "dl_btn_win_x64",
            fallbackLabel: "Download for Windows (x64)",
            suffix: "windows-x86_64-setup.exe",
          };
    }
    if (combined.includes("linux")) {
      return {
        id: "linux-x86_64",
        labelKey: "dl_btn_linux",
        fallbackLabel: "Download for Linux (x86-64)",
        suffix: "linux-x86_64.tar.gz",
      };
    }
    return {
      id: "all",
      labelKey: "dl_btn_latest",
      fallbackLabel: "Download latest release",
      suffix: null,
    };
  }

  function refreshDynamicTranslations() {
    if (detectedPlatform) {
      const primaryLabel = document.getElementById("hero-download-label");
      if (primaryLabel) {
        primaryLabel.textContent = tr(detectedPlatform.labelKey, detectedPlatform.fallbackLabel);
      }
    }

    const dateEl = document.getElementById("release-date");
    if (dateEl && currentPublishedAt) {
      const d = new Date(currentPublishedAt);
      if (!Number.isNaN(d.getTime())) {
        dateEl.textContent = d.toLocaleDateString(currentLocale(), {
          year: "numeric",
          month: "short",
          day: "numeric",
        });
      }
    }

    const activeStageTab = document.querySelector('.stage-tab[aria-selected="true"]');
    const stageTitle = document.getElementById("stage-title");
    const stageCaption = document.getElementById("stage-caption");
    if (activeStageTab && stageTitle && stageCaption) {
      const tKey = activeStageTab.getAttribute("data-title-key");
      const cKey = activeStageTab.getAttribute("data-caption-key");
      if (tKey) stageTitle.textContent = tr(tKey, stageTitle.textContent);
      if (cKey) stageCaption.textContent = tr(cKey, stageCaption.textContent);
    }

    document.querySelectorAll(".copy-btn").forEach((btn) => {
      if (btn.dataset.copied !== "true") {
        btn.textContent = tr("copy", "Copy");
      }
    });
  }

  function applyReleaseData(tag, assetsMap, publishedAt) {
    const version = tag.replace(/^v/, "");
    const cleanTag = `v${version}`;
    if (publishedAt) currentPublishedAt = publishedAt;

    document.querySelectorAll("[data-release-version]").forEach((el) => {
      el.textContent = cleanTag;
    });

    const assetUrl = (suffix) => {
      const expectedName = `sekhmetx-${cleanTag}-${suffix}`;
      if (assetsMap && assetsMap[expectedName]) {
        return assetsMap[expectedName];
      }
      return `${RELEASES_BASE}/download/${cleanTag}/${expectedName}`;
    };

    detectedPlatform = detectPlatform();
    const primaryBtn = document.getElementById("hero-download-btn");
    if (primaryBtn) {
      primaryBtn.href = detectedPlatform.suffix ? assetUrl(detectedPlatform.suffix) : `${RELEASES_BASE}/latest`;
    }

    document.querySelectorAll("[data-asset-suffix]").forEach((link) => {
      const suffix = link.getAttribute("data-asset-suffix");
      if (suffix === "SHA256SUMS") {
        link.href = (assetsMap && assetsMap.SHA256SUMS) || `${RELEASES_BASE}/download/${cleanTag}/SHA256SUMS`;
      } else if (suffix) {
        link.href = assetUrl(suffix);
      }
    });

    const releaseNotesLink = document.getElementById("release-notes-link");
    if (releaseNotesLink) {
      releaseNotesLink.href = `${RELEASES_BASE}/tag/${cleanTag}`;
    }

    refreshDynamicTranslations();
  }

  async function hydrateLatestRelease() {
    applyReleaseData(`v${FALLBACK_VERSION}`, null, null);
    try {
      const resp = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
        headers: { Accept: "application/vnd.github+json" },
      });
      if (!resp.ok) return;
      const data = await resp.json();
      if (!data || !data.tag_name) return;
      const assetsMap = {};
      if (Array.isArray(data.assets)) {
        for (const a of data.assets) {
          if (a && a.name && a.browser_download_url) {
            assetsMap[a.name] = a.browser_download_url;
          }
        }
      }
      applyReleaseData(data.tag_name, assetsMap, data.published_at);
    } catch {
      // Keep static fallback URLs silently if offline or rate-limited.
    }
  }

  function setupWorkstationTabs() {
    const tabs = document.querySelectorAll(".stage-tab");
    const imgs = document.querySelectorAll(".stage-img");
    const title = document.getElementById("stage-title");
    const caption = document.getElementById("stage-caption");
    if (!tabs.length || !imgs.length || !title || !caption) return;

    tabs.forEach((tab) => {
      tab.addEventListener("click", () => {
        const targetId = tab.getAttribute("aria-controls");
        tabs.forEach((t) => t.setAttribute("aria-selected", String(t === tab)));
        imgs.forEach((img) => {
          img.hidden = img.id !== targetId;
        });
        const tKey = tab.getAttribute("data-title-key");
        const cKey = tab.getAttribute("data-caption-key");
        title.textContent = tKey ? tr(tKey, "") : "";
        caption.textContent = cKey ? tr(cKey, "") : "";
      });
    });
  }

  function setupTabGroup(tabSelector, panelAttr) {
    const tabs = document.querySelectorAll(tabSelector);
    if (!tabs.length) return;

    tabs.forEach((tab) => {
      tab.addEventListener("click", () => {
        const targetId = tab.getAttribute(panelAttr);
        tabs.forEach((t) => {
          const active = t === tab;
          t.setAttribute("aria-selected", String(active));
          const panelId = t.getAttribute(panelAttr);
          const panel = panelId ? document.getElementById(panelId) : null;
          if (panel) {
            panel.hidden = !active;
          }
        });
        const activePanel = targetId ? document.getElementById(targetId) : null;
        if (activePanel) activePanel.hidden = false;
      });
    });
  }

  function setupCopyButtons() {
    document.querySelectorAll(".copy-btn").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const codeId = btn.getAttribute("data-copy-target");
        const pre = codeId ? document.getElementById(codeId) : null;
        if (!pre) return;
        const text = pre.textContent.trim();
        try {
          await navigator.clipboard.writeText(text);
          btn.dataset.copied = "true";
          btn.textContent = tr("copied", "Copied");
          setTimeout(() => {
            btn.dataset.copied = "false";
            btn.textContent = tr("copy", "Copy");
          }, 1600);
        } catch {
          btn.textContent = tr("copy_fallback", "Select & copy");
        }
      });
    });
  }

  document.addEventListener("DOMContentLoaded", () => {
    if (window.SekhmetI18n && typeof window.SekhmetI18n.init === "function") {
      window.SekhmetI18n.onChange(refreshDynamicTranslations);
      window.SekhmetI18n.init();
    }
    hydrateLatestRelease();
    setupWorkstationTabs();
    setupTabGroup(".feature-tab", "aria-controls");
    setupTabGroup(".pkg-tab", "aria-controls");
    setupCopyButtons();
  });
})();
