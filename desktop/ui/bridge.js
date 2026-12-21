// WebView boundary. Rust owns queries, form validation and escaped HTML.
"use strict";
const $ = selector => document.querySelector(selector);
const { invoke } = window.__TAURI__.core;
const main = $("#main");
const palette = $("#actions");
let current = "home", params = {}, serial = 0, timer;
function notify(text) {
  const bar = $("output");
  bar.textContent = String(text);
  bar.hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => bar.hidden = true, 9000);
}
async function show(page, query = {}, keep = false) {
  const request = ++serial;
  const scroll = main.scrollTop;
  const open = new Set();
  if (keep) main.querySelectorAll("details").forEach((d,i) => {
    if (d.open) open.add(d.dataset.key || i);
  });
  try {
    const fragment = await invoke("screen", { page, params: query });
    if (serial !== request) return;
    main.innerHTML = fragment;
    current = main.firstElementChild.dataset.screen;
    params = query;
    document.querySelectorAll("aside [data-view]").forEach(b =>
      b.classList.toggle("active", b.dataset.view === (current === "onboarding" ? "profile" : current)));
    main.querySelectorAll("details").forEach((d, i) => d.open = open.has(d.dataset.key || i));
    main.scrollTop = keep ? scroll : 0;
  } catch (error) {
    if (current === "home") main.textContent = "Could not open workspace. " + error;
    notify(error);
  }
}
function confirmChange(text) {
  const modal = $("#confirmation");
  modal.querySelector("p").textContent = text;
  modal.returnValue = "cancel";
  modal.showModal();
  return new Promise(resolve => modal.addEventListener("close", () =>
    resolve(modal.returnValue === "confirm"), { once: true }));
}
function preview(text, kind) {
  const element = document.createElement(kind === "screenshot" ? "img" : "pre");
  if (kind === "screenshot") element.src = text;
  else element.textContent = text;
  $("#viewer div").replaceChildren(element);
  $("#viewer").showModal();
}
async function change(button, action, fields) {
  if (button.disabled) return;
  if (button.dataset.confirm && !await confirmChange(button.dataset.confirm)) return;
  button.disabled = true;
  const version = serial;
  try {
    const message = await invoke("change", {action, fields});
    if (action === "artifact") return preview(message, fields.kind);
    notify(message);
    if (serial !== version || ["open","export","backup","discover"].includes(action)) return;
    if (action === "profile") return show("profile");
    await show(current, params, true);
  } catch (error) { notify(error); }
  finally { button.disabled = false; }
}
document.addEventListener("submit", event => {
  const form = event.target;
  if (!form.dataset.action) return;
  event.preventDefault();
  const fields = Object.fromEntries(new FormData(form));
  const submitter = event.submitter || form.querySelector("button");
  const action = submitter.dataset.command || form.dataset.action;
  if (action === "filter") return show(current, fields);
  change(submitter, action, fields);
});
document.addEventListener("click", event => {
  const b = event.target.closest("button");
  if (!b) return;
  if (b.matches(".close")) return b.closest("dialog").close();
  if (palette.contains(b)) palette.close();
  const {view, id, detail, page, paused, action, ...rest} = b.dataset;
  if (view) return show(view, id ? {id} : {});
  if (page != null) return show(current, {...params, page, id:""});
  if (paused != null) return show(current, {...params, paused});
  if (detail != null) return show(current, {...params, id:detail});
  if (action) change(b, action, {...rest, id:id || ""});
});
document.addEventListener("input", event => {
  const input = event.target;
  const target = input.id === "board-search" ? "form.line" :
    input === $("#actions input") ? "#actions nav button" : "";
  if (target) document.querySelectorAll(target).forEach(row =>
    row.hidden = !row.textContent.toLowerCase().includes(input.value.toLowerCase()));
});
document.addEventListener("change", async event => {
  if (event.target.id !== "resume") return;
  const file = event.target.files[0];
  const summary = $('textarea[name="f10"]');
  if (!file) return;
  try {
    if (file.size > 5000000) throw Error("Select a file under 5 MB");
    const reader = new FileReader();
    const encoded = await new Promise((resolve,reject) => {
      reader.onload = () => resolve(reader.result.split(",")[1]);
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
    const text = await invoke("import_resume", {encoded});
    if (!summary.isConnected) return;
    if (summary.value && !await confirmChange("Replace the current summary with extracted text?")) return;
    summary.value = text;
    notify("Review the extracted text before saving.");
  } catch (error) { notify(error); }
});
function quick() {
  const nav = $("#actions nav");
  nav.replaceChildren(...[...document.querySelectorAll('aside nav button, header [data-action]')].map(b => b.cloneNode(true)));
  $("#actions input").value = "";
  palette.showModal();
  $("#actions input").focus();
}
$("#palette").onclick = quick;
document.addEventListener("keydown", e => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k" && !$("dialog[open]")) {
    e.preventDefault(); quick();
  }
});
document.body.classList.toggle("dark", localStorage.theme === "dark");
$("#theme").onclick = () => localStorage.theme = document.body.classList.toggle("dark") ? "dark" : "light";
window.__TAURI__.event.listen("activity-changed", () => {
  if (!["dashboard","review","runs","applications"].includes(current)) return;
  if ($("dialog[open]") || $("main form:focus-within") || $("main [data-action]:disabled")) return;
  show(current,params,true);
}).catch(notify);
window.__TAURI__.event.listen("discovery-started", () => $("#activity").textContent = "Checking boards…").catch(notify);
window.__TAURI__.event.listen("discovery-finished", ({payload}) => {
  $("#activity").textContent = "Local workspace";
  notify(payload);
  if (["dashboard","jobs","runs"].includes(current) && !main.contains(document.activeElement)) show(current,params,true);
}).catch(notify);
show("home");
