// x sniper: the window's logic.
//
// Rust (src-tauri/src/main.rs) makes the requests to x.com and touches files;
// everything else happens here. Opened in a normal browser instead of the app,
// the page runs a demo with made-up answers so the UI can be worked on.
"use strict";

const T = window.__TAURI__;
const DEMO = !T;
const $ = (id) => document.getElementById(id);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const now = () => Date.now() / 1000;

// ------------------------------------------------------------------ backend

const demo = { remaining: 100, reset: Math.floor(now()) + 900 };

const api = DEMO
  ? {
      async check() {
        await sleep(250);
        demo.remaining = Math.max(0, demo.remaining - 1);
        const r = Math.random();
        return { status: r < 0.04 ? "free" : r < 0.98 ? "taken" : "error", detail: r >= 0.98 ? "timeout" : "",
                 limit: 100, remaining: demo.remaining, reset: demo.reset };
      },
      verify: async () => (await sleep(300), { status: "ok", name: "Demo account", username: "demo", avatar: "" }),
      read: async (f) => localStorage.getItem("xs:" + f) || "",
      append: async (f, line) => localStorage.setItem("xs:" + f, (localStorage.getItem("xs:" + f) || "") + line + "\n"),
      write: async (f, c) => localStorage.setItem("xs:" + f, c),
      openDir: async () => {},
      openCredit: async () => {},
    }
  : {
      check: (username) => T.core.invoke("check", { username, cookie: cookieHeader(), ct0: session.ct0 }),
      verify: () => T.core.invoke("verify", { cookie: cookieHeader(), ct0: session.ct0 }),
      read: (file) => T.core.invoke("data_read", { file }),
      append: (file, line) => T.core.invoke("data_append", { file, line }),
      write: (file, content) => T.core.invoke("data_write", { file, content }),
      openDir: () => T.core.invoke("open_data_dir"),
      openCredit: (which) => T.core.invoke("open_credit", { which }),
    };

// ------------------------------------------------------------------ state

// Everything here is saved to session.json in the app's data folder.
const DEFAULTS = {
  auth_token: "",
  ct0: "",
  jar: null,          // every cookie from a pasted JSON export, if one was pasted
  profile: null,      // last confirmed account: { name, username, avatar }
  source: "dark",     // dark | dictionary | random
  min: 5,
  max: 15,
  chars: "a1",        // random names: a = letters, a1 = + digits, a1_ = + underscore
  hitsOnly: false,
};
const session = { ...DEFAULTS };

const lists = {};        // word lists by name, loaded the first time they're needed
let queue = [];
let checked = new Set(); // every name with a real answer, so nothing is checked twice
let hits = [];           // [name, category]
const stats = { checked: 0, free: 0 };
const rate = { limit: null, remaining: null, reset: null };
let running = false;
let wake = null;         // ends the current wait early when Stop is pressed

const SOURCE_LABEL = { dark: "dark words", dictionary: "dictionary", random: "random" };
const CHARSETS = {
  a: "abcdefghijklmnopqrstuvwxyz",
  a1: "abcdefghijklmnopqrstuvwxyz0123456789",
  a1_: "abcdefghijklmnopqrstuvwxyz0123456789_",
};

// Sends every pasted cookie if we have them (closest to a real browser),
// otherwise just the two that matter.
function cookieHeader() {
  const jar = { ...(session.jar || {}), auth_token: session.auth_token, ct0: session.ct0 };
  return Object.entries(jar)
    .filter(([k, v]) => k && v)
    .map(([k, v]) => `${k}=${String(v).replace(/[\r\n;]/g, "")}`)
    .join("; ");
}

const hasSession = () => Boolean(session.auth_token && session.ct0);

// ------------------------------------------------------------------ screen

const fmt = (s) => {
  s = Math.max(0, Math.round(s));
  return s >= 60 ? `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s` : `${s}s`;
};
const clock = () => new Date().toTimeString().slice(0, 8);
const setStatus = (text) => ($("status").textContent = text);

function renderStats() {
  $("s-checked").textContent = stats.checked.toLocaleString();
  $("s-free").textContent = stats.free.toLocaleString();
  $("s-window").textContent = rate.remaining == null ? "–" : `${rate.remaining}/${rate.limit}`;
  $("s-reset").textContent = rate.reset ? fmt(rate.reset - now()) : "–";
  $("s-queue").textContent =
    session.source === "random" ? "random" : running || queue.length ? queue.length.toLocaleString() : "–";
}
setInterval(renderStats, 1000);

function feed(kind, name, detail = "") {
  if (session.hitsOnly && !["free", "err", "lim"].includes(kind)) return;
  const li = document.createElement("li");
  li.className = kind;
  li.innerHTML = '<span class="t"></span><span class="n"></span><span class="d"></span>';
  li.children[0].textContent = clock();
  li.children[1].textContent = name;
  li.children[2].textContent = detail;
  const ol = $("feed");
  ol.prepend(li);
  while (ol.children.length > 400) ol.lastChild.remove();
}

function renderHits() {
  const ol = $("hits");
  ol.textContent = "";
  for (const [name, cat] of [...hits].reverse()) {
    const li = document.createElement("li");
    li.innerHTML = "<span></span><span></span>";
    li.children[0].textContent = "@" + name;
    li.children[1].textContent = SOURCE_LABEL[cat] || cat || "";
    li.onclick = async () => {
      try { await navigator.clipboard.writeText(name); } catch {}
      li.children[1].textContent = "copied";
      setTimeout(() => (li.children[1].textContent = SOURCE_LABEL[cat] || cat || ""), 1200);
    };
    ol.append(li);
  }
  $("hitcount").textContent = hits.length || "";
}

function showProfile(state) {
  const p = session.profile;
  const img = $("p-avatar");
  img.hidden = !(p && p.avatar);
  if (p && p.avatar && img.getAttribute("src") !== p.avatar) img.src = p.avatar;
  $("p-name").textContent = p ? p.name || "@" + p.username : "Not signed in";
  $("p-handle").textContent =
    state === "checking" ? "Checking session…" :
    state === "dead" ? "Session expired, add new cookies" :
    state === "error" && !p ? "Couldn't reach X" :
    p ? "@" + p.username : "Add a session in Settings";
  $("profile").classList.toggle("expired", state === "dead");
}

// Saving should never take the app down, but the user should hear about it once.
let saveWarned = false;
async function save(fn) {
  try { await fn(); }
  catch (e) {
    if (!saveWarned) feed("err", "Couldn't save results", String(e).slice(0, 60));
    saveWarned = true;
  }
}

// ------------------------------------------------------------------ names

async function loadList(name) {
  if (lists[name]) return lists[name];
  const res = await fetch(`${name}.tsv`);
  if (!res.ok) throw new Error(`${name}.tsv is missing`);
  lists[name] = (await res.text()).split("\n")
    .map((line) => line.split("\t"))
    .filter((parts) => parts[0])
    .map(([n, , w]) => [n.trim().toLowerCase(), parseFloat(w) || 1]);
  return lists[name];
}

function lengthRange() {
  const lo = Math.min(15, Math.max(4, +session.min || 5));
  return [lo, Math.min(15, Math.max(lo, +session.max || 15))];
}

// Weighted shuffle without repeats (Efraimidis-Spirakis): every name gets a
// random key, bigger weights tend to get bigger keys, then sort by key.
async function buildQueue() {
  queue = [];
  if (session.source === "random") return;
  const [lo, hi] = lengthRange();
  const skip = new Set([...checked, ...hits.map((h) => h[0])]);
  queue = (await loadList(session.source))
    .filter(([n]) => n.length >= lo && n.length <= hi && !skip.has(n))
    .map(([n, w]) => [Math.pow(Math.random(), 1 / Math.max(w, 0.01)), n])
    .sort((a, b) => b[0] - a[0])
    .map(([, n]) => n);
}

function randomName() {
  const [lo, hi] = lengthRange();
  const set = CHARSETS[session.chars] || CHARSETS.a1;
  const rnd = new Uint32Array(hi + 1);
  for (let tries = 0; tries < 200; tries++) {
    crypto.getRandomValues(rnd);
    const len = lo + (rnd[hi] % (hi - lo + 1));
    let name = "";
    for (let i = 0; i < len; i++) name += set[rnd[i] % set.length];
    // X doesn't like handles that start or end with an underscore
    if (!checked.has(name) && !/^_|_$/.test(name)) return name;
  }
  return null; // range so small that everything's been tried
}

const nextName = () => (session.source === "random" ? randomName() : queue.shift());

// ------------------------------------------------------------------ the loop

// X allows about 100 checks per 15 minutes. Spreading what's left of the
// window evenly means we never slam into the limit; the small random extra
// keeps the rhythm from looking robotic.
function secondsUntilNext(minDelay = 3) {
  const left = (rate.reset ?? now() + 900) - now();
  if (rate.remaining !== null && rate.remaining <= 0) return Math.max(left, 0) + 3;
  const per = rate.remaining ? left / rate.remaining : minDelay;
  return Math.max(minDelay, per) + 0.3 + Math.random() * 1.2;
}

async function wait(seconds, label = "Next check in") {
  const end = now() + seconds;
  await new Promise((resolve) => {
    wake = resolve;
    const timer = setInterval(tick, 250);
    function tick() {
      const left = end - now();
      if (!running || left <= 0) { clearInterval(timer); resolve(); return; }
      setStatus(`${label} ${fmt(left)}`);
    }
    tick();
  });
  wake = null;
}

async function run() {
  if (!DEMO && !hasSession()) {
    switchTab("settings");
    flash("Add your session first.");
    return;
  }

  running = true;
  $("run").textContent = "Stop";
  $("run").classList.add("live");
  $("art").classList.remove("hit");
  setStatus("Loading names…");
  try {
    await buildQueue();
  } catch (e) {
    stop(`Couldn't load the word list: ${e.message}`);
    return;
  }
  renderStats();

  const tries = new Map(); // name -> attempts, so one bad name can't loop forever
  const retry = [];
  let offline = 0;         // network errors in a row

  while (running) {
    const name = retry.shift() || nextName();
    if (!name) break;
    setStatus(`Checking ${name}`);

    let r;
    try { r = await api.check(name); }
    catch (e) { r = { status: "error", detail: String(e).slice(0, 40) }; }
    if (r.limit != null) rate.limit = r.limit;
    if (r.remaining != null) rate.remaining = r.remaining;
    if (r.reset != null) rate.reset = r.reset;

    if (r.status === "dead") {
      feed("err", "Session expired or blocked", r.detail);
      showProfile("dead");
      stop("X stopped accepting this session. Add fresh cookies in Settings.");
      return;
    }
    if (r.status === "outdated") {
      feed("err", "X changed its username check", r.detail);
      stop("X changed how its username check works and the new one couldn't be found. Get the latest x sniper.");
      return;
    }

    if (r.status === "limited" || r.status === "error") {
      const n = (tries.get(name) || 0) + 1;
      tries.set(name, n);
      if (n <= 3) r.status === "limited" ? retry.unshift(name) : retry.push(name);

      if (r.status === "limited") {
        feed("lim", "Rate limited, waiting for the reset");
      } else if (r.detail === "network" || r.detail === "timeout") {
        offline++;
        if (offline >= 3) {
          feed("err", "No connection to X", "retrying in 30s");
          await wait(30, "Offline, retrying in");
          continue;
        }
      } else {
        feed("err", name, r.detail || "error");
      }
    } else {
      offline = 0;
      stats.checked++;
      checked.add(name);
      save(() => api.append("checked.txt", `${name}\t${r.status}`));

      if (r.status === "free") {
        stats.free++;
        hits.push([name, session.source]);
        save(() => api.append("hits.txt", `${name}\t${session.source}\t${new Date().toISOString()}`));
        feed("free", name, "free");
        $("art").classList.add("hit"); // colour comes back on a hit
        renderHits();
      } else {
        feed("taken", name, "taken");
      }
    }

    renderStats();
    if (running) await wait(secondsUntilNext());
  }
  stop(running ? "Went through every name in this list." : "Stopped");
}

function stop(message = "Stopped") {
  running = false;
  if (wake) wake();
  $("run").textContent = "Start";
  $("run").classList.remove("live");
  setStatus(message);
  renderStats();
}

$("run").onclick = () => (running ? stop() : run());

// ------------------------------------------------------------------ session

// offline or a dead link: hide the picture so the silhouette behind it shows
$("p-avatar").onerror = () => ($("p-avatar").hidden = true);

async function verifySession() {
  if (!hasSession()) {
    session.profile = null;
    showProfile("none");
    return "none";
  }
  showProfile("checking");
  let r;
  try { r = await api.verify(); }
  catch (e) { r = { status: "error", detail: String(e) }; }
  if (r.status === "ok") {
    session.profile = { name: r.name, username: r.username, avatar: r.avatar };
    await save(() => api.write("session.json", JSON.stringify(session)));
  }
  showProfile(r.status);
  return r.status;
}

// Takes a cookie export from a browser extension ([{ name, value }, ...]),
// the same wrapped in { cookies: [...] }, or a plain { name: value } object.
function parseCookieJson(text) {
  const raw = JSON.parse(text);
  const list = Array.isArray(raw) ? raw : Array.isArray(raw?.cookies) ? raw.cookies : null;
  const jar = {};
  if (list) {
    for (const c of list) if (c && c.name) jar[c.name] = String(c.value ?? "");
  } else if (raw && typeof raw === "object") {
    for (const [k, v] of Object.entries(raw)) jar[k] = String(v);
  }
  if (!jar.auth_token || !jar.ct0) throw new Error("That JSON has no auth_token and ct0 cookies.");
  return jar;
}

// ------------------------------------------------------------------ settings tab

function switchTab(name) {
  document.querySelectorAll(".tab").forEach((t) => t.classList.toggle("on", t.dataset.tab === name));
  document.querySelectorAll(".pane").forEach((p) => p.classList.toggle("on", p.id === "p-" + name));
}
document.querySelectorAll(".tab").forEach((t) => (t.onclick = () => switchTab(t.dataset.tab)));
$("profile").onclick = () => switchTab("settings");

let formSource = session.source;
function pickSource(value) {
  formSource = value;
  document.querySelectorAll("#f-source button").forEach((b) => b.classList.toggle("on", b.dataset.v === value));
  $("settings").classList.toggle("random", value === "random");
}
document.querySelectorAll("#f-source button").forEach((b) => (b.onclick = () => pickSource(b.dataset.v)));

function fillForm() {
  $("f-auth").value = session.auth_token;
  $("f-ct0").value = session.ct0;
  $("f-json").value = "";
  $("f-jar").textContent = session.jar ? `Using ${Object.keys(session.jar).length} cookies from pasted JSON.` : "";
  $("f-min").value = session.min;
  $("f-max").value = session.max;
  $("f-chars").value = session.chars;
  $("f-hitsonly").checked = Boolean(session.hitsOnly);
  pickSource(session.source);
}

let flashTimer;
function flash(message) {
  $("f-msg").textContent = message;
  clearTimeout(flashTimer);
  flashTimer = setTimeout(() => ($("f-msg").textContent = ""), 4000);
}

$("settings").onsubmit = async (e) => {
  e.preventDefault();
  const before = cookieHeader();

  const json = $("f-json").value.trim();
  if (json) {
    try {
      const jar = parseCookieJson(json);
      Object.assign(session, { jar, auth_token: jar.auth_token, ct0: jar.ct0 });
    } catch (err) {
      flash(err instanceof SyntaxError ? "That isn't valid JSON." : err.message);
      return;
    }
  } else {
    const auth = $("f-auth").value.trim();
    const ct0 = $("f-ct0").value.trim();
    if (auth !== session.auth_token || ct0 !== session.ct0) session.jar = null; // typed new ones, drop the old export
    Object.assign(session, { auth_token: auth, ct0 });
  }

  session.source = formSource;
  session.min = Math.min(15, Math.max(4, +$("f-min").value || 5));
  session.max = Math.min(15, Math.max(session.min, +$("f-max").value || 15));
  session.chars = $("f-chars").value;
  session.hitsOnly = $("f-hitsonly").checked;

  const changedCookies = cookieHeader() !== before;
  if (changedCookies) session.profile = null;
  await save(() => api.write("session.json", JSON.stringify(session)));
  fillForm();
  renderStats();

  if (!changedCookies || !hasSession()) {
    flash(running ? "Saved. Name settings apply next time you press Start." : "Saved.");
    return;
  }
  flash("Saved. Checking the session…");
  const state = await verifySession();
  flash(
    state === "ok" ? `Signed in as @${session.profile.username}.` :
    state === "dead" ? "X didn't accept these cookies. Copy them again from a logged-in tab." :
    "Saved, but X couldn't be reached to confirm it."
  );
};

$("f-clear").onclick = async () => {
  Object.assign(session, { auth_token: "", ct0: "", jar: null, profile: null });
  await save(() => api.write("session.json", JSON.stringify(session)));
  fillForm();
  showProfile("none");
  flash("Session cleared.");
};

$("open-dir").onclick = async () => {
  try { await api.openDir(); }
  catch (e) { setStatus(`Couldn't open the data folder: ${e}`); }
};

// ------------------------------------------------------------------ credits

$("credit-ok").onclick = () => $("credit").classList.add("gone");
document.querySelectorAll("[data-credit]").forEach((b) => (b.onclick = () => api.openCredit(+b.dataset.credit)));

// ------------------------------------------------------------------ start up

(async () => {
  try {
    const saved = JSON.parse((await api.read("session.json")) || "{}");
    if (saved.source === "words") saved.source = "dark"; // name used by older versions
    Object.assign(session, saved);
  } catch {
    setStatus("Settings file was damaged, starting fresh.");
  }
  fillForm();
  showProfile(session.profile ? "ok" : "none");
  verifySession();

  try {
    checked = new Set((await api.read("checked.txt")).split("\n").map((l) => l.split("\t")[0].trim().toLowerCase()).filter(Boolean));
    hits = (await api.read("hits.txt")).split("\n").filter((l) => l.trim()).map((l) => l.split("\t"));
  } catch (e) {
    feed("err", "Couldn't read saved results", String(e).slice(0, 60));
  }
  renderHits();
  renderStats();
  if (!$("status").textContent) setStatus(hasSession() || DEMO ? "Ready" : "Add your session in Settings.");
})();
