// ==UserScript==
// @name         ShojiWM AI Live Activity Bridge
// @namespace    https://local.shojiwm
// @version      1.0.0
// @description  Prefixes ChatGPT, Claude.ai, and Gemini tab titles with status markers for shoji-bar-4
// @match        https://chatgpt.com/*
// @match        https://chat.openai.com/*
// @match        https://claude.ai/*
// @match        https://gemini.google.com/*
// @match        https://aistudio.google.com/*
// @grant        none
// @run-at       document-idle
// ==/UserScript==

(() => {
  const PREFIX_RE = /^(?:⏳|❓|✅)\s+/;
  let lastState = "idle";
  let doneTimer = null;

  function isGenerating() {
    return Boolean(
      document.querySelector(
        'button[data-testid="stop-button"], ' +
          'button[aria-label*="Stop generating" i], ' +
          'button[aria-label*="Stop response" i], ' +
          'button[aria-label*="Stop streaming" i], ' +
          'button[aria-label*="Stop" i][class*="stop" i]'
      )
    );
  }

  function needsInput() {
    return Boolean(
      document.querySelector(
        'button[data-testid*="approve" i], ' +
          'button[aria-label*="Allow once" i], ' +
          'button[aria-label*="Approve" i]'
      )
    );
  }

  function applyPrefix(prefix) {
    const clean = document.title.replace(PREFIX_RE, "");
    const next = prefix ? `${prefix} ${clean}` : clean;
    if (document.title !== next) {
      document.title = next;
    }
  }

  function sync() {
    const nextState = needsInput()
      ? "waiting"
      : isGenerating()
      ? "working"
      : "idle";

    if (nextState === "waiting") {
      clearTimeout(doneTimer);
      doneTimer = null;
      applyPrefix("❓");
    } else if (nextState === "working") {
      clearTimeout(doneTimer);
      doneTimer = null;
      applyPrefix("⏳");
    } else if (lastState === "working") {
      applyPrefix("✅");
      clearTimeout(doneTimer);
      doneTimer = setTimeout(() => {
        if (lastState === "idle") applyPrefix("");
      }, 6500);
    } else if (!doneTimer && PREFIX_RE.test(document.title)) {
      applyPrefix("");
    }
    lastState = nextState;
  }

  const observer = new MutationObserver(() => sync());
  observer.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["aria-label", "data-testid", "disabled"],
  });
  setInterval(sync, 1200);
  sync();
})();
