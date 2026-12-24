// The launcher's window: shows the stage the player is at (get the game, make it, play) from the
// state main.rs reports, and runs each step through its commands; progress comes back as events.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;

const $ = (id) => document.getElementById(id);
let state = null;
let taskName = null;
let asking = false; // the player is being asked about a download (askFirst)
let makeAfterCompiler = false; // Windows and Linux: Make the game gets zig first, then makes it

const MB = (b) => (b ? `${Math.round(b / 1048576)} MB` : "");

function show(id) {
  for (const s of document.querySelectorAll(".screen")) s.hidden = s.id !== id;
}

function setError(id, text) {
  const e = $(id);
  e.textContent = text || "";
  e.hidden = !text;
}

const TASK_TITLES = {
  download: "Downloading EV Nova",
  unpack: "Unpacking EV Nova",
  make: "Making the game",
  edition: "Downloading the edition",
  compiler: "Getting a C compiler",
};

async function refresh() {
  state = await invoke("state");
  $("version").textContent = `v${state.version}`;
  $("home-1").textContent = state.home + "/EV Nova";
  renderSource();
  $("game-dir").textContent = state.game.dir || "none yet";
  $("change").hidden = !state.game.dir;

  if (state.running) return show("running");
  if (state.task) return showTask(state.task);
  if (asking) return;
  if (!state.game.dir || !state.game.ok) {
    setError("get-error", state.game.dir ? state.game.error : "");
    checkSite();
    return show("get");
  }
  if (!state.made || state.outdated) {
    const mac = state.os === "macos";
    const cc = state.compiler;
    // on a Mac the player picks Apple's command line tools or zig; elsewhere the launcher just gets zig
    const fetchZig = !mac && !cc.ok && cc.can_download;
    $("make-title").textContent = state.outdated ? "Make the game again" : "Make the game";
    $("make-text").textContent = state.outdated
      ? "This launcher has a newer engine than the game was made with. Making it again takes a few minutes; only the changed parts are compiled."
      : mac
        ? `${state.game.name} is made for this Mac from the game's own code. It happens once, takes a few minutes, and needs nothing from the internet.`
        : `${state.game.name} is made for this computer from the game's own code. It happens once and takes a few minutes.` +
          (fetchZig ? " It needs a C compiler, zig, from ziglang.org: you're asked before it's downloaded." : "");
    renderGot();
    $("cc-name").textContent = cc.ok ? cc.name : fetchZig ? "zig, once you say it may be downloaded" : mac ? "none on this Mac" : "none on this computer";
    $("cc-name").className = cc.ok || fetchZig ? "ok" : "missing";
    $("xcode").hidden = cc.ok || !mac;
    $("zig").hidden = cc.ok || !cc.can_download || !mac;
    $("make-go").disabled = !cc.ok && !fetchZig;
    return show("make");
  }
  renderPlay();
  renderDisplay();
  show("play");
}

// Where the game comes from, said before anything is downloaded: the launcher needs the Windows
// version, whichever computer this is, since it makes the game from that version's EV Nova.exe.
// The checksums are the list's (mirror.json), for a player checking their own download.
function renderSource() {
  const s = state.source;
  $("get-text").textContent =
    "First, get the Windows version of EV Nova. It's free from escape-velocity.games. The launcher converts its EV Nova.exe into a game made for " +
    (state.os === "macos" ? "this Mac, so the Mac download there won't work." : state.os === "linux" ? "this Linux computer." : "this computer.");
  $("src-name").textContent = [s.name, s.version].filter(Boolean).join(" ") + ", for Windows" + (s.size ? ` (${MB(s.size)})` : "");
  row("src-url", s.url);
  row("src-sha", s.sha256);
  row("src-md5", s.md5);
}

// One line of a source box, gone when there's nothing to say; `ok` says how a checksum compared.
function row(id, text, ok, whose) {
  const dd = $(id);
  dd.textContent = text || "";
  dd.hidden = dd.previousElementSibling.hidden = !text;
  if (!text || ok === undefined) return;
  const s = document.createElement("span");
  s.className = ok ? "ok" : "note";
  s.textContent = ok ? ` ✓ matches${whose ? ` ${whose}'s` : ""}` : " not a release's own zip";
  dd.append(s);
}

// Whether the site still has the listed file, going by the size and date it gives: that's all it says
// without sending the whole file, so that's all this claims. Asked once, as the screen first shows. A different one there is most likely a newer release than the launcher knows.
let siteAsked = false;
async function checkSite() {
  if (siteAsked) return;
  siteAsked = true;
  const now = $("src-now");
  now.className = "dim small";
  now.textContent = "checking…";
  const said = await invoke("check_source").catch(() => "unknown");
  const since = new Date(state.source.modified);
  const day = isNaN(since) ? "" : ` (${since.toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" })})`;
  now.className = (said === "same" ? "ok" : said === "different" ? "note" : "dim") + " small";
  now.textContent = {
    same: `✓ same size and date on the site now${day}`,
    different: `the site has another file now; this one, ${state.source.version}, is what the launcher uses`,
  }[said] || "couldn't check the site just now";
}

// What the game is made from: the zip it came in, with checksums worked out from that very file, and
// its EV Nova.exe, known by its own.
function renderGot() {
  const g = state.got;
  row("got-from", !g ? (state.game.downloaded ? "Downloaded by the launcher" : "Your EV Nova folder") : g.from ? `Downloaded from ${g.from}` : `Your zip, ${g.file}`);
  row("got-sha", g && g.sha256, g && g.listed, g && g.sha256_by);
  row("got-md5", g && g.md5, g && g.listed);
  row("made-sha", state.game.sha256);
  const s = document.createElement("span");
  s.className = "ok";
  s.textContent = ` ✓ ${state.game.name}`;
  $("made-sha").append(s);
}

function renderPlay() {
  const eds = $("editions");
  eds.textContent = "";
  for (const e of state.editions) {
    const row = document.createElement("div");
    row.className = "edition" + (e.name === state.edition ? " on" : "");
    row.innerHTML = `<span class="dot"></span><span><div class="name"></div><div class="about"></div></span>`;
    row.querySelector(".name").textContent = e.name;
    row.querySelector(".about").textContent = e.about;
    if (!e.installed) {
      const g = document.createElement("span");
      g.className = "get";
      g.textContent = `Download ${MB(e.size)}`.trim();
      row.appendChild(g);
    }
    row.onclick = () => pickEdition(e);
    eds.appendChild(row);
  }
  const pl = $("plugins");
  pl.textContent = "";
  $("plug-hint").textContent = `for ${state.edition}`;
  if (!state.plugins.length) {
    const d = document.createElement("div");
    d.className = "empty";
    d.textContent = "No plug-ins yet. Put .rez files, .evn files or plug-in folders in the Plug-ins folder.";
    pl.appendChild(d);
  }
  for (const p of state.plugins) {
    const row = document.createElement("label");
    row.className = "plugin";
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = p.on;
    box.onchange = async () => {
      try {
        await invoke("set_plugin", { name: p.name, on: box.checked });
      } catch (err) {
        box.checked = !box.checked;
        setError("play-error", String(err));
      }
    };
    const name = document.createElement("span");
    name.textContent = p.name;
    row.append(box, name);
    pl.appendChild(row);
  }
}

// Display: full screen or a window (the game fills either), and the zoom. Auto is the screen's own
// scale (2x on a Retina screen), so the game is the size everything else on it is; None gives the
// game every pixel: more of space, everything smaller. Saved where the game reads it.
function renderDisplay() {
  const d = state.display;
  const scale = Math.round((window.devicePixelRatio || 1) * 100) / 100;
  segmented($("disp-window"), [
    { label: "Full screen", on: !d.window, set: { window: false } },
    { label: "Window", on: d.window, set: { window: true } },
  ]);
  segmented($("disp-zoom"), [
    { label: `Auto (${scale}×)`, on: d.zoom !== 1, set: { zoom: 0 } },
    { label: "None", on: d.zoom === 1, set: { zoom: 1 } },
  ]);
  $("disp-hint").textContent = d.zoom === 1
    ? "None: every pixel of the screen. More of space, everything smaller."
    : "Auto: the game is the size everything else on this screen is.";
}

function segmented(el, choices) {
  el.textContent = "";
  for (const c of choices) {
    const b = document.createElement("button");
    b.textContent = c.label;
    b.className = c.on ? "on" : "";
    b.onclick = async () => {
      const d = { ...state.display, ...c.set };
      try {
        await invoke("set_display", { window: d.window, zoom: d.zoom });
        state.display = d;
        renderDisplay();
      } catch (err) {
        setError("play-error", String(err));
      }
    };
    el.appendChild(b);
  }
}

// Every download but the game's (whose own screen says all this) is shown first, with where it's from
// and its checksum, and starts only when the player says so.
function askFirst(title, why, offer) {
  $("ask-title").textContent = title;
  $("ask-why").textContent = why;
  row("ask-url", offer.url);
  row("ask-size", MB(offer.size));
  row("ask-sha", offer.sha256);
  row("ask-md5", offer.md5);
  asking = true;
  show("ask");
  return new Promise((answer) => {
    const say = (yes) => async () => {
      asking = false;
      if (!yes) await refresh();
      answer(yes);
    };
    $("ask-yes").onclick = say(true);
    $("ask-no").onclick = say(false);
  });
}

const askZig = () =>
  askFirst("Download a C compiler?", "The launcher makes the game with a C compiler, and this computer has none it can use. zig is a free one. It's kept in the launcher's own folder, and used only for this.", state.compiler.zig);

async function pickEdition(e) {
  setError("play-error", "");
  if (!e.installed) {
    if (!e.offer) return setError("play-error", `There's no download for ${e.name}.`);
    if (!(await askFirst(`Download ${e.name}?`, `${e.name} (${e.about}) is a total conversion: game data that EV Nova loads. It isn't on this computer yet. It goes in ${state.home}/${e.name}.`, e.offer))) return;
  }
  try {
    const ready = await invoke("set_edition", { name: e.name });
    if (ready) await refresh();
    else showTask("edition");
  } catch (err) {
    setError("play-error", String(err));
  }
}

function showTask(name) {
  taskName = name;
  $("task-title").textContent = TASK_TITLES[name] || "Working…";
  $("task-cancel").disabled = false;
  show("task");
}

async function startTask(cmd, name, errId, args) {
  setError(errId, "");
  $("task-fill").style.width = "0%";
  $("task-step").textContent = "";
  $("task-log").textContent = "";
  try {
    await invoke(cmd, args);
    showTask(name);
  } catch (err) {
    setError(errId, String(err));
  }
}

listen("task-progress", (ev) => {
  $("task-fill").style.width = `${(ev.payload.fraction * 100).toFixed(1)}%`;
  $("task-step").textContent = ev.payload.step;
});

listen("task-log", (ev) => {
  const log = $("task-log");
  log.textContent += ev.payload + "\n";
  if (log.textContent.length > 60000) log.textContent = log.textContent.slice(-40000);
  log.scrollTop = log.scrollHeight;
});

listen("task-done", async (ev) => {
  taskName = null;
  const thenMake = makeAfterCompiler && ev.payload.task === "compiler";
  makeAfterCompiler = false;
  await refresh();
  if (thenMake && ev.payload.ok && state.compiler.ok) return startTask("make_game", "make", "make-error");
  if (!ev.payload.ok) {
    const where = { download: "get-error", unpack: "get-error", make: "make-error", compiler: "make-error", edition: "play-error" }[ev.payload.task] || "play-error";
    setError(where, ev.payload.message);
  }
});

listen("game-ended", async (ev) => {
  await refresh();
  if (!ev.payload.ok && ev.payload.message) setError("play-error", "The game stopped: " + whyStopped(ev.payload.message) + "\nThe whole story is in Log, at the bottom.");
});

// the game's log ends with many lines; the one that says why is the FATAL line, else the last one
function whyStopped(log) {
  const lines = log.split("\n").map((l) => l.trim()).filter(Boolean);
  const fatal = lines.find((l) => l.includes("FATAL"));
  return (fatal || lines[lines.length - 1] || "").replace(/^\[recomp\]\s*/, "");
}

$("download").onclick = () => startTask("download_game", "download", "get-error");

async function chooseFolder() {
  const path = await dialog.open({ directory: true, title: "Choose your EV Nova folder" });
  if (!path) return;
  try {
    await invoke("choose_folder", { path });
    setError("get-error", "");
  } catch (err) {
    setError("get-error", String(err));
    show("get");
    return;
  }
  await refresh();
}

$("choose-zip").onclick = async () => {
  const path = await dialog.open({ title: "Choose the EV Nova zip you downloaded", filters: [{ name: "Zip files", extensions: ["zip"] }] });
  if (path) startTask("choose_zip", "unpack", "get-error", { path });
};
$("src-page").onclick = () => invoke("open_source").catch((err) => setError("get-error", String(err)));
$("choose").onclick = chooseFolder;
$("change").onclick = chooseFolder;
$("make-go").onclick = async () => {
  if (state && state.os !== "macos" && !state.compiler.ok) {
    if (!(await askZig())) return;
    makeAfterCompiler = true;
    return startTask("get_compiler", "compiler", "make-error");
  }
  startTask("make_game", "make", "make-error");
};
$("zig").onclick = async () => {
  if (await askZig()) startTask("get_compiler", "compiler", "make-error");
};
$("xcode").onclick = async () => {
  try {
    await invoke("install_xcode_tools");
    setError("make-error", "Apple's installer is open. When it's done, come back here; this window notices on its own.");
  } catch (err) {
    setError("make-error", String(err));
  }
};
$("task-cancel").onclick = async () => {
  $("task-cancel").disabled = true;
  await invoke("cancel");
};
$("open-plugins").onclick = () => invoke("open_folder", { which: "plugins" });
$("open-pilots").onclick = () => invoke("open_folder", { which: "pilots" });
$("open-log").onclick = () => invoke("open_folder", { which: "log" });

// The launcher's own updates (update.rs): GitHub's latest release of EVN-Native, when it's newer than
// this one, shows in the footer and opens its page. Checked as the window opens (GitHub at most every
// 12 hours) and when the version is clicked.
let release = null;
function showUpdate(r) {
  release = r || null;
  $("update").hidden = !release;
  if (release) {
    $("update").textContent = `EV Nova ${release.version} is out: get it`;
    $("update").title = release.name;
  }
}
$("update").onclick = () => release && invoke("open_release", { url: release.url });
$("version").onclick = async () => {
  const v = $("version");
  const was = `v${state ? state.version : ""}`;
  v.textContent = "Checking…";
  let said = "Up to date";
  try {
    showUpdate(await invoke("check_update", { force: true }));
    if (release) said = was;
  } catch (err) {
    said = "Couldn't reach GitHub";
  }
  v.textContent = said;
  setTimeout(() => (v.textContent = was), 2500);
};
invoke("check_update", { force: false }).then(showUpdate).catch(() => {});
$("play-go").onclick = async () => {
  setError("play-error", "");
  try {
    await invoke("play");
    show("running");
  } catch (err) {
    setError("play-error", String(err));
  }
};

// a stage that waits on something outside (the command line tools installing) is checked again
// when the window comes back to the front
window.addEventListener("focus", () => {
  if (!taskName && state && !state.running) refresh();
});

refresh();
