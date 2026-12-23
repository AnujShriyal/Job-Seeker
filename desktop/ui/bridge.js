// WebView boundary. Rust owns queries, form validation and escaped HTML.
"use strict";
const $ = selector => document.querySelector(selector);
const { invoke } = window.__TAURI__.core;
const app = $("#app");
let current = "home", params = {}, serial = 0, timer;

function notify(text) {
  const bar = $("output");
  bar.textContent = String(text);
  bar.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => bar.hidden = true, 9000);
}

function currentTheme() {
  return document.documentElement.getAttribute("data-theme") === "light" ? "light" : "dark";
}

function syncTheme() {
  const theme = currentTheme();
  document.querySelectorAll(".theme-option[data-theme-set]").forEach(button => {
    const active = button.dataset.themeSet === theme;
    button.classList.toggle("active", active);
    button.setAttribute("aria-checked", active ? "true" : "false");
  });
}

function setTheme(theme) {
  const next = theme === "light" ? "light" : "dark";
  document.documentElement.setAttribute("data-theme", next);
  try {
    localStorage.setItem("js-theme", next);
    localStorage.removeItem("theme");
  } catch (error) { /* storage unavailable */ }
  syncTheme();
}

function syncSidebar() {
  const collapsed = document.documentElement.classList.contains("sidebar-collapsed");
  document.querySelectorAll("[data-sidebar-toggle]").forEach(button => {
    const label = collapsed ? "Expand sidebar" : "Collapse sidebar";
    button.setAttribute("aria-label", label);
    button.title = label;
  });
}

function toggleSidebar() {
  const collapsed = document.documentElement.classList.toggle("sidebar-collapsed");
  try { localStorage.setItem("js-sidebar", collapsed ? "1" : "0"); } catch (error) { /* storage unavailable */ }
  syncSidebar();
}

function syncChrome() {
  syncTheme();
  syncSidebar();
}

async function show(page, query = {}, keep = false) {
  const request = ++serial;
  const main = $("#main");
  const scroll = main ? main.scrollTop : 0;
  const open = new Set();
  if (keep) app.querySelectorAll("details").forEach((d, i) => {
    if (d.open) open.add(d.dataset.key || i);
  });
  try {
    const fragment = await invoke("screen", { page, params: query });
    if (serial !== request) return;
    app.innerHTML = fragment;
    const shell = app.querySelector("[data-screen]");
    current = shell ? shell.dataset.screen : page;
    params = query;
    app.querySelectorAll("details").forEach((d, i) => {
      if (open.has(d.dataset.key || i)) d.open = true;
    });
    syncChrome();
    const view = $("#main");
    if (view) view.scrollTop = keep ? scroll : 0;
  } catch (error) {
    if (current === "home") {
      app.textContent = "Could not open workspace. " + error;
    }
    notify(error);
  }
}

function confirmChange(text, button) {
  const modal = $("#confirmation");
  const submits = button.dataset.mode === "autonomous" || button.dataset.op === "approve";
  const confirm = modal.querySelector('[value="confirm"]');
  confirm.textContent = button.textContent.trim() || "Confirm";
  confirm.classList.toggle("btn-danger", submits);
  confirm.classList.toggle("btn-primary", !submits);
  modal.querySelector("#confirm-title").textContent = submits ? "Submit to employer?" :
    button.dataset.mode === "assisted" ? "Assisted review" : "Confirm action";
  modal.querySelector("#confirm-text").textContent = text;
  modal.returnValue = "cancel";
  modal.showModal();
  return new Promise(resolve => modal.addEventListener("close", () =>
    resolve(modal.returnValue === "confirm"), { once: true }));
}

function preview(text, kind) {
  const element = document.createElement(kind === "screenshot" ? "img" : "pre");
  if (kind === "screenshot") {
    element.alt = "Proof of submission";
    element.src = text;
  } else {
    element.textContent = text;
  }
  $("#viewer .viewer-body").replaceChildren(element);
  $("#viewer").showModal();
}

async function change(button, action, fields) {
  if (button.disabled) return;
  if (button.dataset.confirm && !await confirmChange(button.dataset.confirm, button)) return;
  button.disabled = true;
  const version = serial;
  try {
    const message = await invoke("change", { action, fields });
    if (action === "artifact") return preview(message, fields.kind);
    notify(message);
    if (serial !== version || ["open", "export", "backup", "artifact"].includes(action)) return;
    if (action === "discover") return;
    if (action === "profile") return show("profile");
    await show(current, params, true);
  } catch (error) { notify(error); }
  finally { button.disabled = false; }
}

/* ------------------------------------------------------------------ Palette */

function paletteItems() {
  const palette = $("#actions");
  if (!palette) return [];
  return [...palette.querySelectorAll(".palette-item")].filter(item => !item.hidden);
}

function selectPaletteItem(index) {
  const items = paletteItems();
  if (!items.length) return;
  const clamped = Math.max(0, Math.min(index, items.length - 1));
  items.forEach((item, i) => item.classList.toggle("selected", i === clamped));
  items[clamped].scrollIntoView({ block: "nearest" });
}

function movePalette(delta) {
  const items = paletteItems();
  if (!items.length) return;
  const index = items.findIndex(item => item.classList.contains("selected"));
  selectPaletteItem((index < 0 ? 0 : index + delta + items.length) % items.length);
}

function filterPalette(term) {
  const palette = $("#actions");
  if (!palette) return;
  const query = String(term || "").trim().toLowerCase();
  let visible = 0;
  palette.querySelectorAll(".palette-item").forEach(item => {
    const match = !query || item.textContent.toLowerCase().includes(query);
    item.hidden = !match;
    item.classList.remove("selected");
    if (match) visible += 1;
  });
  palette.querySelectorAll(".palette-group").forEach(group => {
    const has = [...group.querySelectorAll(".palette-item")].some(item => !item.hidden);
    group.hidden = !has;
  });
  const empty = $("#palette-empty");
  if (empty) empty.hidden = visible > 0;
  selectPaletteItem(0);
}

function openPalette() {
  const palette = $("#actions");
  if (!palette) return;
  const input = $("#palette-input");
  if (input) input.value = "";
  filterPalette("");
  if (!palette.open) palette.showModal();
  if (input) {
    input.focus();
    input.select();
  }
}

function closePalette() {
  const palette = $("#actions");
  if (palette && palette.open) palette.close();
}

/* ------------------------------------------------------------------- Tabs */

function activateDetailTab(button) {
  const panel = button.closest(".detail-panel");
  if (!panel) return;
  const tab = button.dataset.detailTab;
  panel.querySelectorAll("[data-detail-tab]").forEach(t => {
    const active = t === button;
    t.classList.toggle("active", active);
    t.setAttribute("aria-selected", active ? "true" : "false");
  });
  panel.querySelectorAll("[data-tab-panel]").forEach(p => {
    p.hidden = p.dataset.tabPanel !== tab;
  });
}

/* --------------------------------------------------------------- Onboarding */

function onboardingContext() {
  const form = document.querySelector("form.onboarding-panel");
  if (!form) return null;
  const steps = [...form.querySelectorAll("[data-ob-step]")];
  if (!steps.length) return null;
  const rail = document.querySelector("[data-ob-rail]");
  const items = rail ? [...rail.querySelectorAll("[data-ob-indicator]")] : [];
  let index = steps.findIndex(step => !step.hidden);
  if (index < 0) index = 0;
  return {
    form,
    steps,
    items,
    back: form.querySelector("[data-ob-back]"),
    next: form.querySelector("[data-ob-next]"),
    save: form.querySelector("[data-ob-save]"),
    index,
  };
}

function showOnboardingStep(index) {
  const ctx = onboardingContext();
  if (!ctx) return;
  const clamped = Math.max(0, Math.min(index, ctx.steps.length - 1));
  ctx.steps.forEach((step, i) => { step.hidden = i !== clamped; });
  ctx.items.forEach((item, i) => {
    item.classList.toggle("active", i === clamped);
    item.classList.toggle("done", i < clamped);
    const dot = item.querySelector(".ob-step-dot");
    if (dot) {
      dot.classList.toggle("active", i === clamped);
      dot.textContent = i < clamped ? "✓" : String(i + 1);
    }
  });
  if (ctx.back) ctx.back.hidden = clamped === 0;
  if (ctx.next) ctx.next.hidden = clamped === ctx.steps.length - 1;
  if (ctx.save) ctx.save.hidden = clamped !== ctx.steps.length - 1;
}

function validateVisible(step) {
  const controls = [...step.querySelectorAll("input, textarea, select")].filter(input =>
    input.type !== "hidden" && input.type !== "file" && !input.disabled);
  for (const control of controls) {
    if (!control.checkValidity()) {
      control.reportValidity();
      control.focus();
      return false;
    }
  }
  return true;
}

function moveOnboarding(delta) {
  const ctx = onboardingContext();
  if (!ctx) return;
  if (delta > 0 && !validateVisible(ctx.steps[ctx.index])) return;
  showOnboardingStep(ctx.index + delta);
  const view = $("#main");
  if (view) view.scrollTop = 0;
}

/* --------------------------------------------------------------- Job walk */

function selectJobRow(rows, row) {
  if (!row) return;
  rows.forEach(item => item.classList.toggle("active", item === row));
  row.focus({ preventScroll: true });
  row.scrollIntoView({ block: "nearest", behavior: "smooth" });
}

function walkJobs(direction) {
  const rows = [...app.querySelectorAll(".job-row")];
  if (!rows.length) return;
  const index = rows.findIndex(row => row.classList.contains("active") || row === document.activeElement);
  const nextIndex = index < 0
    ? (direction > 0 ? 0 : rows.length - 1)
    : Math.max(0, Math.min(rows.length - 1, index + direction));
  selectJobRow(rows, rows[nextIndex]);
}

/* ------------------------------------------------------------------ Events */

document.addEventListener("submit", event => {
  const form = event.target;
  if (!form.dataset.action) return;
  event.preventDefault();
  if (form.classList.contains("onboarding-panel")) {
    const ctx = onboardingContext();
    if (ctx) {
      for (let i = 0; i < ctx.steps.length; i += 1) {
        if (!validateVisible(ctx.steps[i])) {
          showOnboardingStep(i);
          return;
        }
      }
    }
  }
  const fields = Object.fromEntries(new FormData(form));
  const submitter = event.submitter || form.querySelector("button");
  const action = submitter.dataset.command || form.dataset.action;
  if (action === "filter") return show(current, fields);
  change(submitter, action, fields);
});

function jumpTo(id) {
  const target = document.getElementById(id);
  if (!target) return;
  target.tabIndex = -1;
  target.focus({preventScroll:true});
  target.scrollIntoView({block:"start"});
}

document.addEventListener("click", async event => {
  const button = event.target.closest("button");
  if (!button) return;
  if (button.matches(".close")) {
    const dialog = button.closest("dialog");
    if (dialog) dialog.close();
    return;
  }
  if (button.matches("[data-sidebar-toggle]")) return toggleSidebar();
  if (button.matches("[data-theme-set]")) return setTheme(button.dataset.themeSet);
  if (button.matches("[data-detail-tab]")) return activateDetailTab(button);
  if (button.matches("[data-ob-next]")) return moveOnboarding(1);
  if (button.matches("[data-ob-back]")) return moveOnboarding(-1);
  if (button.matches("[data-palette-open]")) return openPalette();
  const palette = $("#actions");
  if (palette && palette.contains(button)) closePalette();
  const { view, id, detail, page, paused, action, ...rest } = button.dataset;
  if (button.dataset.period || button.dataset.offset) {
    return show("dashboard", { ...params, ...button.dataset }, true);
  }
  if (button.dataset.jump) return jumpTo(button.dataset.jump);
  if (view) {
    await show(view, id ? { id } : {});
    if (button.dataset.section) jumpTo(button.dataset.section);
    return;
  }
  if (page != null) return show(current, { ...params, page, id: "" });
  if (paused != null) return show(current, { ...params, paused });
  if (detail != null) {
    await show(current, { ...params, id: detail });
    if (current === "review") jumpTo(detail ? "job-detail" : "shortlist");
    return;
  }
  if (action) change(button, action, { ...rest, id: id || "" });
});

document.addEventListener("input", event => {
  const input = event.target;
  input.closest(".settings-form")?.classList.add("edited");
  if (!(input instanceof HTMLInputElement)) return;
  if (input.id === "palette-input") return filterPalette(input.value);
  if (input.id === "board-search") {
    const query = input.value.trim().toLowerCase();
    app.querySelectorAll(".board-row").forEach(row => {
      row.hidden = Boolean(query) && !row.textContent.toLowerCase().includes(query);
    });
  }
});

async function reviewResume(form, draft) {
  const dialog = $("#resume-review");
  const body = dialog.querySelector(".viewer-body");
  body.replaceChildren();
  const names = { f0:"Full name", f1:"Email", f2:"Phone", f3:"City", f4:"State", f5:"Country",
    f7:"LinkedIn", f8:"GitHub", f9:"Portfolio", f10:"Summary", resume_keywords:"Skill keywords" };
  const choices = [];
  for (const [key, title] of Object.entries(names)) {
    const field = form.elements.namedItem(key);
    const suggestion = draft[key] || (key === "f10" ? draft.raw : "");
    if (!field || !suggestion || field.value === suggestion) continue;
    const label = document.createElement("label");
    label.className = "field-group";
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = !field.value && Boolean(draft[key]);
    const heading = document.createElement("span");
    heading.append(box, " " + title + (field.value ? " (replace current value)" : ""));
    if (key === "f10" && !draft.f10) heading.append(" · full text, no summary heading found");
    const input = document.createElement(key === "f10" ? "textarea" : "input");
    input.setAttribute("aria-label", title);
    input.className = "field";
    input.value = suggestion;
    if (key === "f10") input.rows = 5;
    const group = document.createElement("div");
    group.className = "field-group";
    if (key === "f10" || key === "resume_keywords") group.classList.add("wide");
    label.append(heading);
    group.append(label, input);
    body.append(group);
    choices.push({box, input, field});
  }
  if (!choices.length) return notify("No new résumé fields detected.");
  function updateCount() {
    const selected = choices.filter(({box}) => box.checked).length;
    $("#selection-count").textContent = selected + " of " + choices.length + " selected";
    dialog.querySelector('[value="apply"]').disabled = selected === 0;
  }
  body.onchange = updateCount;
  updateCount();
  dialog.returnValue = "cancel";
  dialog.showModal();
  await new Promise(resolve => dialog.addEventListener("close", resolve, {once:true}));
  if (dialog.returnValue === "apply" && form.isConnected) {
    for (const {box, input, field} of choices) if (box.checked) field.value = input.value;
    notify("Review your profile before saving.");
  }
  body.replaceChildren();
}

document.addEventListener("change", async event => {
  if (!(event.target instanceof HTMLInputElement) || event.target.id !== "resume") return;
  const file = event.target.files[0];
  const summary = $('textarea[name="f10"]');
  if (!file) return;
  try {
    if (file.size > 5000000) throw Error("Select a file under 5 MB");
    const reader = new FileReader();
    const encoded = await new Promise((resolve, reject) => {
      reader.onload = () => resolve(String(reader.result).split(",")[1]);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
    const draft = JSON.parse(await invoke("import_resume", { encoded }));
    if (summary?.isConnected) await reviewResume(summary.form, draft);
  } catch (error) { notify(error); }
  finally { event.target.value = ""; }
});

document.addEventListener("keydown", event => {
  const palette = $("#actions");
  if (palette && palette.open) {
    if (event.key === "ArrowDown") { event.preventDefault(); return movePalette(1); }
    if (event.key === "ArrowUp") { event.preventDefault(); return movePalette(-1); }
    if (event.key === "Enter") {
      event.preventDefault();
      const selected = palette.querySelector(".palette-item.selected");
      if (selected) selected.click();
      return;
    }
    if (event.key === "Escape") { event.preventDefault(); return closePalette(); }
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    if (palette && palette.open) closePalette();
    else openPalette();
    return;
  }
  const target = event.target;
  const typing = target instanceof HTMLElement && (
    target.tagName === "INPUT" || target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT" || target.isContentEditable
  );
  if (typing || document.querySelector("dialog[open]")) return;
  if (event.key === "/") {
    event.preventDefault();
    return openPalette();
  }
  if (current === "jobs") {
    if (event.key === "j") { event.preventDefault(); return walkJobs(1); }
    if (event.key === "k") { event.preventDefault(); return walkJobs(-1); }
  }
});

window.__TAURI__.event.listen("activity-changed", () => {
  if (!["dashboard", "review", "runs", "applications"].includes(current)) return;
  const palette = $("#actions");
  if ((palette && palette.open) || document.querySelector("dialog[open]")) return;
  if (app.querySelector("form:focus-within") || app.querySelector("[data-action]:disabled")) return;
  show(current, params, true);
}).catch(notify);

window.__TAURI__.event.listen("worker-status", ({payload}) => {
  const status = $("[data-worker-status]");
  const [message, online] = payload;
  if (status) status.textContent = message;
  for (const item of app.querySelectorAll("[data-online]")) item.dataset.online = String(online);
  const indicator = $(".telemetry");
  if (indicator) indicator.title = message;
  const activity = $("#activity");
  if (activity && activity.textContent !== "Checking boards…") activity.textContent = online ? "Worker online" : "Local only";
  if (["profile", "onboarding", "settings"].includes(current) || $("dialog[open]") || app.querySelector("form:focus-within")) return;
  show(current, params, true);
}).catch(notify);

window.__TAURI__.event.listen("discovery-started", () => {
  const activity = $("#activity");
  if (activity) activity.textContent = "Checking boards…";
}).catch(notify);

window.__TAURI__.event.listen("discovery-finished", ({ payload }) => {
  const activity = $("#activity");
  if (activity) activity.textContent = activity.parentElement.dataset.online === "true" ? "Worker online" : "Local only";
  notify(payload);
  const palette = $("#actions");
  if (["dashboard", "jobs", "runs"].includes(current) && !(palette && palette.open) && !app.contains(document.activeElement)) {
    show(current, params, true);
  }
}).catch(notify);

syncChrome();
show("home");
