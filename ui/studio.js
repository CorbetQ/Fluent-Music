(function () {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const all = (s) => [...document.querySelectorAll(s)];
  const post = (type, data = {}) => window.chrome.webview.postMessage({ type, ...data });
  const clamp = (v, l, h) => Math.max(l, Math.min(v, h));
  const paths = {
    sun: "M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0",
    moon: "M21 13A9 9 0 1 1 11 3a8 8 0 0 0 10 10Z",
    question: "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M9 9q0-3 3-3t3 3c0 3-3 2-3 5m0 3v.2",
    panel: "M3 4h18v16H3zM9 4v16",
    library: "M4 4v16M8 4v16m4-16v16m4-15 4 14",
    search: "M16 10a6 6 0 1 1-12 0 6 6 0 1 1 12 0M15 15l6 6",
    folder: "M3 19V5h7l2 2h9v12z",
    undo: "M8 4 3 9l5 5M3 9h12a6 6 0 0 1 0 12h-2",
    redo: "M16 4l5 5-5 5M21 9H9a6 6 0 0 0 0 12h2",
    play: "M7 4v16l13-8Z",
    pause: "M6 4h4v16H6zM14 4h4v16h-4z",
    stop: "M6 6h12v12H6z",
    rec: "M19 12a7 7 0 1 1-14 0 7 7 0 1 1 14 0",
    loop: "M3 11V8q0-2 2-2h15l-3-3m3 3-3 3M21 13v3q0 2-2 2H4l3 3m-3-3 3-3",
    rewind: "M5 5v14m14 0L8 12l11-7z",
    download: "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
    arrange: "M3 4h10v4H3zM7 10h14v4H7zM3 16h12v4H3z",
    copy: "M4 15V4h11m-6 5h11v11H9z",
    paste: "M8 5H5v16h14V5h-3M8 3h8v4H8zM9 12h6m-6 4h4",
    next: "M3 5h7v14H3zm9 7h9m-4-4 4 4-4 4",
    bin: "M4 6h16M9 6V3h6v3m-9 0 1 15h10l1-15m-8 4v7m4-7v7",
    plus: "M12 4v16M4 12h16",
    minus: "M4 12h16",
    left: "M15 5l-7 7 7 7",
    right: "M9 5l7 7-7 7",
    sound: "M3 9h4l5-4v14l-5-4H3zM16 8q5 4 0 8m3-11q7 7 0 14",
    grid: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
    mixer: "M5 3v6m0 5v7m7-18v10m0 5v3m7-18v3m0 5v10M3 9h4v5H3zM10 13h4v5h-4zM17 6h4v5h-4z",
    piano: "M2 5h20v14H2zm5 0v14M12 5v14m5-14v14M6 5v7h2V5m8 0v7h2V5",
    expand: "M4 10V4h6m4 0h6v6m0 4v6h-6m-4 0H4v-6",
    close: "M6 6l12 12M6 18 18 6",
    plugin: "M8 3v5m8-5v5M5 8h14v4a7 7 0 0 1-14 0zM12 19v3",
    refresh: "M4 10a8 8 0 0 1 14-4l2 3m0-6v6h-6m6 5a8 8 0 0 1-14 4l-2-3m0 6v-6h6",
    up: "M5 15l7-7 7 7",
    down: "M5 9l7 7 7-7",
    power: "M12 2v10M6 5a9 9 0 1 0 12 0",
    pin: "M8 3h8v4l-4 4-4-4zM12 11v10M3 16h6m6 0h6",
    pop: "M11 5H4v15h15v-7m1-9-9 9m2-9h7v7",
    mix: "M3 8v8m4-13v18m5-15v12m5-15v18m4-13v8",
  };
  function icon(el, key) {
    el.querySelector("svg")?.remove();
    el.insertAdjacentHTML(
      "afterbegin",
      `<svg width="16" height="16" viewBox="0 0 24 24" fill="${["play", "stop", "rec", "pause"].includes(key) ? "currentColor" : "none"}" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${paths[key]}"/></svg>`,
    );
    if (el.title) el.setAttribute("aria-label", el.title);
  }
  all("[data-icon]").forEach((b) => icon(b, b.dataset.icon));
  const palette = ["#5bdbcb", "#93d9a6", "#8fc2ff", "#b5a0ff", "#91adfa", "#f3bb76", "#ee97be", "#bee071"];
  const instruments = {
    kick: "Grosse caisse",
    snare: "Caisse claire",
    hat: "Charleston",
    bass: "Basse ronde",
    keys: "Piano électrique",
    pad: "Nappe douce",
    lead: "Synthé solo",
    sf2: "SoundFont",
  };
  const pitches = { kick: 36, snare: 38, hat: 42, bass: 40 };
  // Les bus survivent au changement de nom, au déplacement et à l’annulation.
  let nextUid = 1;
  function freeUid(reserved = new Set()) {
    while (reserved.has(nextUid)) nextUid = (nextUid % 0xffffffff) + 1;
    const uid = nextUid;
    nextUid = (nextUid % 0xffffffff) + 1;
    return uid;
  }
  function ensureUids(tracks) {
    const reserved = new Set(tracks.map((t) => t.uid)),
      seen = new Set();
    for (const t of tracks) {
      if (!Number.isInteger(t.uid) || t.uid < 1 || t.uid > 0xffffffff || seen.has(t.uid)) {
        t.uid = freeUid(reserved);
        reserved.add(t.uid);
      }
      seen.add(t.uid);
    }
  }
  const trackFor = (k) => ({
    uid: freeUid(),
    instrument: k,
    name: instruments[k],
    notes: [],
    volume: 0.73,
    pan: 0,
    mute: false,
    solo: false,
  });
  const fresh = () => ({
    bpm: 110,
    bars: 8,
    master: 0.82,
    tracks: Object.keys(instruments).slice(0, 7).map(trackFor),
  });
  const isDrum = (t) => ["kick", "snare", "hat"].includes(t.instrument);
  const db = (v) => (v > 0 ? (20 * Math.log10(v)).toFixed(1).replace(".", ",") + " dB" : "−∞ dB");
  let project = fresh(),
    trackIndex = 0,
    bar = 0,
    mode = "drums",
    name = "Rythme d’essai",
    dirty = false,
    playing = false,
    recording = false,
    importing = false,
    looping = true;
  let undo = [],
    redo = [],
    clipboard = null,
    position = 0,
    bank = null,
    activeKeys = new Map(),
    soundTimers = new Map(),
    zoom = 1;
  const track = () => project.tracks[trackIndex];
  const color = (i) => palette[i % palette.length];
  const rack = window.createFluentRack({
    icon,
    post,
    notify,
    releaseKeys,
    play,
    project: () => project,
    playing: () => playing,
    position: () => position,
    markDirty() {
      dirty = true;
      $("projectName").textContent = "●  " + name;
    },
  });
  const playsDrum = (t) => isDrum(t) && !rack.instrument(t.uid);
  const isAudio = (t) => t.instrument === "audio";
  const mix = window.createFluentMix({
    icon,
    post,
    begin,
    changed,
    mutate,
    notify,
    releaseKeys,
    play,
    seek,
    color,
    db,
    project: () => project,
    index: () => trackIndex,
    position: () => position,
    playing: () => playing,
    history: (redo) => run(redo ? "redo" : "undo"),
    rack: (uid) => rack.open(uid),
    live() {
      dirty = true;
      sync();
    },
  });
  const snapshot = () => JSON.stringify({ project, trackIndex, bar, mode });
  // A basic, editable drum grid to check the kit. Nothing plays until the user presses Play.
  for (let m = 0; m < project.bars; m++) {
    [
      [0, 4, 8, 12],
      [4, 12],
      [2, 6, 10, 14],
    ].forEach((steps, i) => {
      const t = project.tracks[i];
      if ((i === 1 && m === 0) || (i === 2 && m < 2)) return;
      for (const k of steps)
        t.notes.push({
          step: m * 16 + k,
          length: 1,
          pitch: pitches[t.instrument],
          velocity: i === 2 ? 64 : 98,
        });
    });
  }
  function notify(text, error = false) {
    $("notice").textContent = text;
    $("notice").title = text;
    $("notice").classList.toggle("err", error);
  }
  function button(parent, label, description, action, cls = "") {
    const b = document.createElement("button");
    b.textContent = label;
    b.className = cls;
    b.title = description;
    b.setAttribute("aria-label", description);
    b.onclick = action;
    parent.append(b);
    return b;
  }
  function div(parent, cls) {
    const n = document.createElement("div");
    n.className = cls;
    parent.append(n);
    return n;
  }
  function begin() {
    undo.push(snapshot());
    if (undo.length > 48) undo.shift();
    redo = [];
  }
  function sync() {
    mix.normalize(project);
    post("sync", { project, dirty });
  }
  function changed() {
    dirty = true;
    sync();
    render();
  }
  function mutate(fn) {
    begin();
    fn();
    changed();
  }
  function history(src, dst) {
    if (!src.length) return;
    releaseKeys();
    const previous = JSON.parse(src.at(-1));
    const restoredIds = new Set(previous.project.tracks.map((t) => t.uid));
    if (
      project.tracks.some((t) => !restoredIds.has(t.uid) && rack.hasSlots(t.uid)) &&
      !confirm(
        "Cette opération supprimera une piste et ses plugins. Les plugins ne pourront pas être restaurés. Continuer ?",
      )
    )
      return;
    dst.push(snapshot());
    src.pop();
    ({ project, trackIndex, bar, mode } = previous);
    changed();
  }
  function audition(index, pitch, velocity = 102) {
    if (window.checkMode) return;
    if (isAudio(project.tracks[index])) {
      seek(project.tracks[index].offset);
      play(true);
      return;
    }
    const k = `${index}-${pitch}`;
    clearTimeout(soundTimers.get(k));
    post("on", { track: index, pitch, velocity });
    soundTimers.set(
      k,
      setTimeout(() => {
        post("off", { track: index, pitch });
        soundTimers.delete(k);
      }, 260),
    );
  }
  function selectTrack(i, force = false) {
    releaseKeys();
    trackIndex = clamp(i, 0, project.tracks.length - 1);
    if (mode !== "mixer" || force) mode = isDrum(track()) ? "drums" : "piano";
    render();
  }
  function setBar(b) {
    bar = clamp(b, 0, project.bars - 1);
    render();
    reveal();
  }
  function reveal() {
    const cell = $("board").querySelector(".cellSel");
    if (!cell) return;
    const timeline = $("timeline"),
      r = cell.getBoundingClientRect(),
      a = timeline.getBoundingClientRect();
    const max = $("board").querySelector(".track").getBoundingClientRect().left;
    if (r.right > max) timeline.scrollLeft += r.right - max + 2;
    if (r.left < a.left) timeline.scrollLeft += r.left - a.left;
    if (r.bottom > a.bottom) timeline.scrollTop += r.bottom - a.bottom + 10;
    if (r.top < a.top + 26) timeline.scrollTop += r.top - a.top - 26;
  }
  function gain(input, read, write, out) {
    let pending = false;
    input.value = read();
    out.textContent = db(read());
    input.oninput = () => {
      if (!pending) begin();
      pending = true;
      dirty = true;
      write(+input.value);
      out.textContent = db(read());
      sync();
    };
    input.onchange = () => {
      if (pending) {
        pending = false;
        changed();
      }
    };
  }
  function assign(instrument) {
    if (isAudio(track()))
      return notify("Sélectionne une piste MIDI ou ajoute une piste pour y affecter un instrument.");
    if (instrument === "sf2" && !bank) {
      post("sf2");
      return;
    }
    mutate(() => {
      const t = track();
      if (t.name === instruments[t.instrument] || t.instrument === "sf2")
        t.name = instrument === "sf2" ? bank.name : instruments[instrument];
      t.instrument = instrument;
      mode = isDrum(t) ? "drums" : "piano";
    });
    audition(trackIndex, pitches[instrument] ?? 60);
  }
  function library() {
    const list = $("sounds"),
      filter = $("search").value.toLocaleLowerCase("fr");
    list.replaceChildren();
    for (const [i, [k, label]] of Object.entries(instruments).entries()) {
      if (k === "sf2" && !bank) continue;
      if (!label.toLocaleLowerCase("fr").includes(filter)) continue;
      const row = div(list, "sound" + (k === track().instrument ? " selected" : ""));
      const picker = button(
        row,
        k === "sf2" ? bank.name : label,
        "Affecter " + label + " à la piste active",
        () => assign(k),
      );
      const sw = document.createElement("b");
      sw.style.background = color(i);
      picker.prepend(sw);
      const play = button(row, "", "Écouter " + label, () => {
        if (k !== "sf2") post("preview", { instrument: k, pitch: pitches[k] ?? 60 });
        else {
          const idx = project.tracks.findIndex((t) => t.instrument === k);
          if (idx >= 0) audition(idx, 60);
          else notify("Affecte SoundFont à une piste pour écouter le son.");
        }
      });
      icon(play, "play");
    }
    $("keys").hidden = isAudio(track());
    $("keyboardHint").hidden = isAudio(track());
    if (isAudio(track())) {
      $("timbre").textContent = "Piste audio";
      $("scope").innerHTML = mix.waveform(track(), 0, 1, 180, 52, color(trackIndex));
      return;
    }
    $("timbre").textContent =
      rack.instrument(track().uid)?.name ??
      (track().instrument === "sf2" ? (bank?.name ?? "Banque manquante") : instruments[track().instrument]);
    const scope = $("scope");
    scope.innerHTML = Array.from({ length: 6 }, (_, i) => {
      const line = Array.from({ length: 181 }, (_, x) => {
        const height =
          Math.sin((x * Math.PI) / 180) * Math.sin(x * 0.099 + trackIndex * 0.4 + i * 0.44) * 15 +
          Math.sin(x * 0.21 - i * 0.26) * 4;
        return (x === 0 ? "M" : "L") + x + " " + (26 + height).toFixed(1);
      }).join("");
      return `<path d="${line}" fill="none" stroke="${color(trackIndex)}" stroke-width="1.4" opacity="${0.28 + i * 0.14}"/>`;
    }).join("");
  }
  function drawClip(cell, notes, t, i, m) {
    const clip = div(cell, "clip"),
      label = document.createElement("small");
    label.textContent = t.name;
    clip.append(label);
    const local = notes.slice(0, 120),
      min = Math.min(...local.map((n) => n.pitch)),
      max = Math.max(...local.map((n) => n.pitch));
    const rects = local
      .map((n) => {
        const x = Math.max(0, n.step - m * 16),
          end = Math.min(16, n.step + n.length - m * 16),
          y = max === min ? 7 : 1 + (14 * (max - n.pitch)) / (max - min);
        return `<rect x="${x * 10}" y="${y}" width="${Math.max(3, (end - x) * 10 - 2)}" height="${isDrum(t) ? 7 : 4}" rx="1" opacity="${0.3 + n.velocity / 183}"/>`;
      })
      .join("");
    clip.insertAdjacentHTML(
      "beforeend",
      `<svg viewBox="0 0 160 20" fill="currentColor" preserveAspectRatio="none" aria-hidden="true">${rects}</svg>`,
    );
  }
  function board() {
    const root = $("board"),
      line = $("timeline"),
      scroll = [line.scrollLeft, line.scrollTop];
    const focus = document.activeElement?.dataset.focus;
    root.replaceChildren();
    root.style.setProperty("--bars", project.bars);
    root.style.setProperty("--rows", project.tracks.length);
    root.style.minWidth = `calc(var(--tracks) + ${project.bars * 45}px)`;
    const ruler = div(root, "ruler");
    for (let m = 0; m < project.bars; m++) {
      const b = button(
        ruler,
        String(m + 1),
        "Début de la mesure " + (m + 1),
        () => {
          seek(m * 16);
          setBar(m);
        },
        m === bar ? "selected" : "",
      );
      b.dataset.focus = "r" + m;
    }
    const header = div(root, "stripHead");
    header.innerHTML = `<strong>${project.tracks.length} pistes</strong><span>FX · Muet · Solo · Gain</span>`;
    project.tracks.forEach((t, i) => {
      const lane = div(root, "lane" + (i === trackIndex ? " active" : ""));
      lane.classList.toggle("audio-track", isAudio(t));
      lane.style.setProperty("--shade", color(i));
      const measures = Array.from({ length: project.bars }, () => []);
      for (const note of t.notes)
        for (
          let k = Math.floor(note.step / 16);
          k < Math.min(project.bars, Math.ceil((note.step + note.length) / 16));
          k++
        )
          measures[k].push(note);
      measures.forEach((notes, m) => {
        const current = i === trackIndex && bar === m;
        const b = button(
          lane,
          "",
          `${t.name}, mesure ${m + 1}, ${notes.length} notes`,
          () => {
            bar = m;
            selectTrack(i, true);
          },
          current ? "cellSel" : "",
        );
        b.dataset.focus = "b" + i + "m" + m;
        b.tabIndex = current ? 0 : -1;
        b.onkeydown = (e) => {
          const dir = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] }[e.key];
          if (!dir) return;
          e.preventDefault();
          bar = clamp(bar + dir[1], 0, project.bars - 1);
          selectTrack(i + dir[0], true);
          root.querySelector(".cellSel").focus({ preventScroll: true });
          reveal();
        };
        if (isAudio(t)) mix.audioCell(b, t, m);
        else if (notes.length) drawClip(b, notes, t, i, m);
      });
      const row = div(root, "track" + (i === trackIndex ? " active" : ""));
      row.dataset.bus = t.uid;
      row.style.setProperty("--shade", color(i));
      button(row, String(i + 1), "Écouter " + t.name, () => audition(i, pitches[t.instrument] ?? 60), "num");
      const pick = button(
        row,
        t.name,
        t.name + " · Double-clic ou F2 pour renommer",
        (e) => {
          if (e.detail === 2) rename(i);
          else if (i !== trackIndex) selectTrack(i);
        },
        "name",
      );
      pick.dataset.focus = "t" + i;
      const plug = button(row, "FX", "Plugins · " + t.name, () => rack.open(t.uid), "track-fx");
      plug.dataset.focus = "fx" + i;
      plug.setAttribute("aria-haspopup", "dialog");
      for (const [field, caption, title] of [
        ["mute", "M", "Muet"],
        ["solo", "S", "Solo"],
      ]) {
        const toggle = button(
          row,
          caption,
          title + " · " + t.name,
          () =>
            mutate(() => {
              t[field] = !t[field];
            }),
          "flag " + field + (t[field] ? " on" : ""),
        );
        toggle.setAttribute("aria-pressed", String(t[field]));
        toggle.dataset.focus = field + i;
      }
      const vol = div(row, "vol"),
        output = document.createElement("span"),
        slider = document.createElement("input");
      slider.type = "range";
      slider.min = 0;
      slider.max = 1.5;
      slider.step = 0.01;
      slider.dataset.focus = "gain" + i;
      slider.setAttribute("aria-label", "Gain de " + t.name);
      vol.append(output, slider);
      gain(
        slider,
        () => t.volume,
        (v) => {
          t.volume = v;
        },
        output,
      );
    });
    div(root, "").id = "head";
    line.scrollLeft = scroll[0];
    line.scrollTop = scroll[1];
    if (focus) root.querySelector('[data-focus="' + focus + '"]')?.focus({ preventScroll: true });
    drawHead();
  }
  function render() {
    $("projectName").textContent = (dirty ? "●  " : "") + name;
    $("projectName").title = name;
    $("bpm").value = +project.bpm.toFixed(2);
    $("bars").value = project.bars;
    $("undo").disabled = !undo.length;
    $("redo").disabled = !redo.length;
    $("previous").disabled = bar === 0;
    $("next").disabled = bar === project.bars - 1;
    $("add").disabled = project.tracks.length >= 32;
    $("remove").disabled = project.tracks.length === 1;
    $("audioImport").disabled = importing || project.tracks.length >= 32;
    $("duplicate").disabled = bar === project.bars - 1 || isAudio(track());
    $("paste").disabled = clipboard === null || isAudio(track());
    $("clear").disabled = $("copy").disabled = $("rec").disabled = isAudio(track());
    if (isAudio(track()) && recording) record(false);
    $("noteMode").textContent = isAudio(track()) ? "Audio" : "Piano roll";
    const noteTab = $("noteMode").parentElement;
    noteTab.title = $("noteMode").textContent + " (F7)";
    icon(noteTab, isAudio(track()) ? "mix" : "piano");
    $("selection").textContent = track().name;
    $("current").textContent = `${bar + 1} / ${project.bars}`;
    for (const b of all("[data-mode]")) {
      const yes = b.dataset.mode === mode;
      b.classList.toggle("selected", yes);
      b.setAttribute("aria-pressed", String(yes));
    }
    gain(
      $("master"),
      () => project.master,
      (v) => {
        project.master = v;
      },
      $("level"),
    );
    library();
    board();
    rack.annotate();
    drawEditor($("editor"), {
      project,
      trackIndex,
      bar,
      mode,
      color,
      selectTrack,
      setBar,
      begin,
      changed,
      audition,
      openMix: mix.open,
      editAudio: mix.editAudio,
    });
  }
  function rename(i) {
    const text = prompt("Nom de la piste", project.tracks[i].name)?.trim().slice(0, 70);
    if (text)
      mutate(() => {
        project.tracks[i].name = text;
      });
  }
  function currentNotes() {
    return track()
      .notes.filter((n) => Math.floor(n.step / 16) === bar)
      .map((n) => ({ ...n, step: n.step - bar * 16 }));
  }
  function pasteNotes(notes) {
    if (!notes) return;
    mutate(() => {
      const t = track();
      t.notes = t.notes.filter((n) => Math.floor(n.step / 16) !== bar);
      for (const n of notes) {
        const step = n.step + bar * 16;
        t.notes.push({ ...n, step, length: Math.min(n.length, project.bars * 16 - step) });
      }
    });
  }
  function duplicate() {
    if (bar + 1 >= project.bars) return;
    const notes = currentNotes();
    bar++;
    pasteNotes(notes);
    reveal();
  }
  function seek(step) {
    position = step;
    post("seek", { step });
    drawHead();
  }
  function drawHead() {
    const s = Math.floor(position),
      h = $("head");
    if (h) h.style.left = `calc((100% - var(--tracks)) * ${position / (project.bars * 16)})`;
    $("time").textContent =
      `${String(Math.floor(s / 16) + 1).padStart(2, "0")}.${(Math.floor(s / 4) % 4) + 1}.${(s % 4) + 1}`;
    editorPlayhead(playing ? s : -1);
    rack.cursor();
    mix.cursor();
  }
  function play(flag) {
    if (!flag) {
      releaseKeys();
      record(false);
    }
    if (flag && position >= project.bars * 16) seek(0);
    playing = flag;
    post("play", { value: flag });
    $("fxPlay").textContent = flag ? "Pause" : "Lecture";
    icon($("fxPlay"), flag ? "pause" : "play");
    $("play").title = playing ? "Pause (Espace)" : "Lecture (Espace)";
    icon($("play"), flag ? "pause" : "play");
    drawHead();
  }
  function record(flag) {
    recording = flag;
    $("rec").classList.toggle("recording", flag);
    $("rec").setAttribute("aria-pressed", String(flag));
    if (flag && !playing) play(true);
    if (flag) notify("Enregistrement des touches du PC · Ctrl + R pour terminer");
  }
  function stop() {
    play(false);
    seek(0);
  }
  function toggleLoop() {
    looping = !looping;
    post("loop", { value: looping });
    $("loop").setAttribute("aria-pressed", String(looping));
    $("loop").classList.toggle("selected", looping);
  }
  function changeTheme(light) {
    document.body.classList.toggle("light", light);
    $("theme").textContent = light ? "Sombre" : "Clair";
    icon($("theme"), light ? "moon" : "sun");
  }
  function reset(p, title, modified, missing, plugins) {
    stop();
    importing = false;
    bank = null;
    clipboard = null;
    undo = [];
    redo = [];
    $("preset").hidden = true;
    $("bankName").textContent = missing
      ? "Relier " + missing.file + " · " + missing.bank + "/" + missing.program
      : "Banques au format .sf2";
    name = title;
    dirty = modified;
    project = p;
    ensureUids(project.tracks);
    rack.reset(plugins);
    trackIndex = bar = 0;
    mode = isDrum(track()) ? "drums" : "piano";
    sync();
    render();
    notify(
      missing
        ? "Banque SF2 à rouvrir dans la bibliothèque. Son mémorisé " +
            missing.bank +
            "/" +
            missing.program +
            "."
        : "Projet prêt.",
      !!missing,
    );
  }
  const canReplace = () => !dirty || confirm("Continuer sans enregistrer le projet actuel ?");
  function switchMode(which) {
    mode = which;
    if (which === "drums" && !isDrum(track())) {
      const i = project.tracks.findIndex(isDrum);
      if (i >= 0) trackIndex = i;
    }
    render();
  }
  function run(action) {
    if (isAudio(track()) && ["copy", "paste", "clear", "duplicate", "rec"].includes(action)) return;
    switch (action) {
      case "open":
      case "import":
        if (canReplace()) post(action);
        break;
      case "new":
        if (canReplace()) {
          post("new");
          reset(fresh(), "Sans titre", false, null);
        }
        break;
      case "fx":
        rack.open(0);
        break;
      case "trackRack":
        rack.open(track().uid);
        break;
      case "mix":
        mix.open();
        break;
      case "audioImport":
        if (!window.checkMode && !importing && project.tracks.length < 32) {
          releaseKeys();
          post("audioImport");
        }
        break;
      case "fxClose":
        $("rack").close();
        break;
      case "fxPlay":
        play(!playing);
        break;
      case "wav":
        if (!$("wav").disabled) mix.openExport();
        break;
      case "midi":
      case "save":
        releaseKeys();
        post(action, { project });
        break;
      case "sf2":
        post("sf2");
        break;
      case "builtin":
        post("builtin");
        break;
      case "help":
        $("guide").showModal();
        break;
      case "dismiss":
        $("guide").close();
        break;
      case "bridge":
        notify("Test du transport audio x64 en cours…");
        post("bridge");
        break;
      case "theme":
        changeTheme(!document.body.classList.contains("light"));
        post("theme", { light: document.body.classList.contains("light") });
        break;
      case "sidebar":
        document.querySelector("main").classList.toggle("closed");
        break;
      case "start":
        seek(0);
        setBar(0);
        break;
      case "undo":
        history(undo, redo);
        break;
      case "redo":
        history(redo, undo);
        break;
      case "play":
        play(!playing);
        break;
      case "rec":
        record(!recording);
        break;
      case "stop":
        stop();
        break;
      case "loop":
        toggleLoop();
        break;
      case "previous":
        setBar(bar - 1);
        break;
      case "next":
        setBar(bar + 1);
        break;
      case "add":
        if (project.tracks.length < 32)
          mutate(() => {
            project.tracks.push(trackFor("keys"));
            ensureUids(project.tracks);
            trackIndex = project.tracks.length - 1;
            mode = "piano";
          });
        reveal();
        break;
      case "remove":
        if (
          project.tracks.length > 1 &&
          (rack.hasSlots(track().uid)
            ? confirm(
                "Supprimer cette piste, ses notes et ses plugins ? Les plugins ne pourront pas être restaurés par l’annulation.",
              )
            : isAudio(track())
              ? confirm("Supprimer cette piste audio du projet ?")
              : !track().notes.length || confirm("Supprimer la piste et ses notes ?"))
        ) {
          releaseKeys();
          mutate(() => {
            project.tracks.splice(trackIndex, 1);
            trackIndex = Math.min(trackIndex, project.tracks.length - 1);
            mode = isDrum(track()) ? "drums" : "piano";
          });
        }
        break;
      case "clear":
        pasteNotes([]);
        break;
      case "copy":
        clipboard = currentNotes();
        $("paste").disabled = false;
        notify("Mesure copiée · Sélectionne la destination puis Ctrl + V");
        break;
      case "paste":
        pasteNotes(clipboard);
        break;
      case "duplicate":
        duplicate();
        break;
      case "expand":
        height(
          document.querySelector(".dock").offsetHeight > innerHeight * 0.45
            ? innerHeight * 0.33
            : innerHeight * 0.53,
        );
        break;
    }
  }
  all("button[id]:not(#rack *,#mixDialog *,#exportDialog *)").forEach((b) => {
    b.onclick = () => run(b.id);
  });
  all("[data-mode]").forEach((b) => {
    b.onclick = () => switchMode(b.dataset.mode);
  });
  $("preset").onchange = () => post("preset", { index: $("preset").selectedIndex });
  $("search").oninput = library;
  $("bpm").onchange = () =>
    mutate(() => {
      project.bpm = clamp(+$("bpm").value || project.bpm, 30, 300);
    });
  $("bars").onchange = () => {
    const length = clamp(Math.round(+$("bars").value) || project.bars, 1, 64);
    if (project.tracks.some((t) => isAudio(t) && t.offset >= length * 16)) {
      $("bars").value = project.bars;
      return notify("Déplace d’abord les clips audio qui commencent après cette durée.", true);
    }
    if (
      length < project.bars &&
      project.tracks.some(
        (t) =>
          (isAudio(t) && mix.audioEnd(t) > length * 16) ||
          t.notes.some((n) => n.step + n.length > length * 16),
      ) &&
      !confirm(
        "Les notes au-delà de la fin seront effacées et les clips audio s’arrêteront à la nouvelle durée. Continuer ?",
      )
    ) {
      $("bars").value = project.bars;
      return;
    }
    mutate(() => {
      project.bars = length;
      bar = Math.min(bar, length - 1);
      for (const t of project.tracks) {
        t.notes = t.notes.filter((n) => n.step < length * 16);
        for (const n of t.notes) n.length = Math.min(n.length, length * 16 - n.step);
      }
      if (position >= length * 16) seek(0);
    });
  };
  const split = $("split");
  function height(px) {
    const h = clamp(px, 186, innerHeight * 0.54);
    document.body.style.setProperty("--dock", `${h}px`);
    split.setAttribute("aria-valuenow", String(Math.round(h)));
  }
  split.onpointerdown = (e) => split.setPointerCapture(e.pointerId);
  split.onpointermove = (e) => {
    if (split.hasPointerCapture(e.pointerId)) height(innerHeight - e.clientY - 32);
  };
  split.onkeydown = (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp")
      height(document.querySelector(".dock").offsetHeight + (e.key === "ArrowUp" ? 15 : -15));
  };
  const codes = [
    "KeyQ",
    "Digit2",
    "KeyW",
    "Digit3",
    "KeyE",
    "KeyR",
    "Digit5",
    "KeyT",
    "Digit6",
    "KeyY",
    "Digit7",
    "KeyU",
    "KeyI",
  ];
  function keyDown(offset) {
    if (activeKeys.has(offset) || isAudio(track())) return;
    const pitch = playsDrum(track())
      ? pitches[track().instrument]
      : (track().instrument === "bass" ? 36 : 60) + offset;
    activeKeys.set(offset, {
      pitch,
      index: trackIndex,
      step: recording ? Math.min(project.bars * 16 - 1, Math.round(position)) : null,
    });
    $("key" + offset).classList.add("pressed");
    post("on", { track: trackIndex, pitch, velocity: 106 });
  }
  function keyUp(offset) {
    const k = activeKeys.get(offset);
    if (!k) return;
    activeKeys.delete(offset);
    $("key" + offset).classList.remove("pressed");
    post("off", { track: k.index, pitch: k.pitch });
    if (k.step === null || !project.tracks[k.index]) return;
    mutate(() => {
      const t = project.tracks[k.index];
      const length = playsDrum(t) ? 1 : clamp(Math.round(position - k.step), 1, project.bars * 16 - k.step);
      t.notes = t.notes.filter((n) => !(n.step === k.step && n.pitch === k.pitch));
      t.notes.push({ step: k.step, length, pitch: k.pitch, velocity: 106 });
    });
  }
  function releaseKeys() {
    for (const key of [...activeKeys.keys()]) keyUp(key);
  }
  for (let i = 0, whites = 0; i < 13; i++) {
    const black = codes[i].startsWith("Digit");
    const key = button(
      $("keys"),
      black ? "" : "AZERTYUI"[whites],
      "Jouer la touche " + (i + 1),
      () => {},
      black ? "black" : "",
    );
    if (black) key.style.left = whites * 12.5 - 4.5 + "%";
    else whites++;
    key.id = "key" + i;
    key.onpointerdown = (e) => {
      key.setPointerCapture(e.pointerId);
      keyDown(i);
    };
    key.onlostpointercapture = () => keyUp(i);
    key.onclick = (e) => {
      if (e.detail === 0) {
        keyDown(i);
        setTimeout(() => keyUp(i), 180);
      }
    };
  }
  window.addEventListener("keydown", (e) => {
    if (
      e.defaultPrevented ||
      $("guide").open ||
      $("rack").open ||
      $("mixDialog").open ||
      $("exportDialog").open
    )
      return;
    if (e.key === "F10") {
      e.preventDefault();
      if (!e.repeat) run("mix");
      return;
    }
    if (e.key === "F9") {
      e.preventDefault();
      if (!e.repeat) run(e.shiftKey ? "fx" : "trackRack");
      return;
    }
    if (e.target.matches("input:not([type=range]),select,textarea")) {
      if (e.key === "Enter") e.target.blur();
      return;
    }
    const ctrl = e.ctrlKey || e.metaKey;
    if (ctrl) {
      if (["Equal", "Minus", "NumpadAdd", "NumpadSubtract", "Digit0", "Numpad0"].includes(e.code)) {
        e.preventDefault();
        const direction = ["Equal", "NumpadAdd"].includes(e.code) ? 1 : -1;
        zoom = e.code.endsWith("0")
          ? 1
          : clamp(
              zoom + direction * 0.1,
              0.7,
              Math.max(1, Math.min(1.8, (innerWidth * zoom) / 820, (innerHeight * zoom) / 500)),
            );
        post("zoom", { value: zoom });
        notify("Zoom de l’interface · " + Math.round(zoom * 100) + " %");
        return;
      }
      const action = {
        n: "new",
        o: "open",
        r: "rec",
        s: "save",
        z: e.shiftKey ? "redo" : "undo",
        y: "redo",
        c: "copy",
        v: "paste",
        d: "duplicate",
      }[e.key.toLowerCase()];
      if (action) {
        e.preventDefault();
        if (!e.repeat) run(action);
      }
      return;
    }
    if (e.altKey) return;
    if (["F6", "F7", "F8"].includes(e.key)) {
      e.preventDefault();
      switchMode({ F6: "drums", F7: "piano", F8: "mixer" }[e.key]);
      return;
    }
    if (e.key === "F2") {
      e.preventDefault();
      rename(trackIndex);
      return;
    }
    if (e.code === "Space" && !e.target.matches("button:focus-visible")) {
      e.preventDefault();
      if (!e.repeat) play(!playing);
      return;
    }
    const i = codes.indexOf(e.code);
    if (i >= 0 && !e.repeat) {
      e.preventDefault();
      keyDown(i);
    }
  });
  window.addEventListener("keyup", (e) => keyUp(codes.indexOf(e.code)));
  window.addEventListener("blur", releaseKeys);
  function showBank(m) {
    bank = m;
    $("bankName").textContent = m.file;
    $("preset").replaceChildren(...m.presets.map((x, i) => new Option(x, i, i === m.index, i === m.index)));
    $("preset").hidden = false;
  }
  window.chrome.webview.addEventListener("message", (e) => {
    const m = e.data;
    if (m.type === "meter") {
      rack.health(m.missed);
      mix.meter(m.loudness);
      position = m.step;
      if (!looping && playing && position >= project.bars * 16) play(false);
      drawHead();
      all(".meter i").forEach(
        (x, i) =>
          (x.style.left =
            Math.max(0, 1 + Math.log10(Math.max(0.001, i % 2 ? m.right : m.left)) / 3) * 100 + "%"),
      );
      const state = $("engine");
      state.textContent = m.status ? "Audio indisponible" : "WASAPI   ·   48 kHz   ·   Stéréo";
      state.title =
        m.status ||
        "Tampon de " +
          m.frames +
          " trames" +
          (m.latency_us
            ? " · Délai du flux annoncé par Windows : " + (m.latency_us / 1000).toFixed(1) + " ms"
            : "");
    } else if (m.type === "rack") {
      const before = rack.instrument(track().uid)?.name;
      rack.accept(m);
      if (before !== rack.instrument(track().uid)?.name) library();
    } else if (m.type === "catalog") {
      rack.catalog(m);
    } else if (m.type === "importing") {
      importing = true;
      $("audioImport").disabled = true;
      notify("Import audio en cours…");
    } else if (m.type === "audioImported") {
      importing = false;
      if (project.tracks.length >= 32) return notify("32 pistes au maximum par projet.", true);
      releaseKeys();
      const t = {
        ...trackFor("audio"),
        name: m.name,
        volume: 1,
        media: m.media,
        frames: m.frames,
        peaks: m.peaks,
        offset: 0,
      };
      mutate(() => {
        project.tracks.push(t);
        ensureUids(project.tracks);
        mix.extend(t);
        trackIndex = project.tracks.length - 1;
        bar = 0;
        mode = "piano";
      });
      reveal();
      const cut = mix.audioEnd(t) > project.bars * 16;
      if ($("mixDialog").open) mix.refresh();
      notify(
        cut ? "Audio ajouté · La lecture s’arrête à 64 mesures." : "Piste audio ajoutée · " + t.name,
        cut,
      );
    } else if (m.type === "exporting") {
      $("wav").disabled = true;
      notify("Export audio en cours…");
    } else if (m.type === "wavError") {
      $("wav").disabled = false;
      notify(m.message, true);
    } else if (m.type === "opened") {
      reset(m.project, m.name, m.dirty, m.font, m.rack);
      if (m.loaded) {
        showBank(m.loaded);
        render();
        notify("Projet et banque Porcelaine restaurés.");
      }
      rack.reportMissing();
    } else if (m.type === "bank") {
      const relink = !bank && project.tracks.some((t) => t.instrument === "sf2");
      for (const t of project.tracks) if (t.instrument === "sf2" && t.name === bank?.name) t.name = m.name;
      showBank(m);
      if (!relink && !isAudio(track()) && track().instrument !== "sf2") assign("sf2");
      else {
        dirty = true;
        sync();
        render();
      }
      notify("Son partagé des pistes SF2 · " + m.name);
    } else if (m.type === "written") {
      if (m.kind === "wav") $("wav").disabled = false;
      if (m.kind === "save") {
        dirty = false;
        name = m.name;
        render();
      }
      notify(m.message || "Enregistré · " + m.file);
    } else if (m.type === "theme") changeTheme(m.light);
    else if (m.type === "error") {
      importing = false;
      $("audioImport").disabled = project.tracks.length >= 32;
      notify(m.message, true);
      if ($("rack").open) rack.error(m.message);
      else if ($("mixDialog").open) mix.error(m.message);
    } else if (m.type === "bridge") {
      notify(m.message);
      alert(m.message);
    }
  });
  post("ready");
  sync();
  render();
  notify("Clique sur une mesure pour l’éditer · Espace pour écouter · Ctrl + R pour enregistrer les touches");
  if (window.checkMode) {
    const count = () => project.tracks[0].notes.length,
      initial = count();
    const test = () => {
      const assert = (ok, why) => {
        if (!ok) throw Error(why);
      };
      assert($("board").querySelectorAll(".lane").length === 7, "Pistes");
      run("fx");
      assert($("rack").open && $("fxMix").disabled && $("fxAsInstrument").disabled, "Sortie principale");
      assert(
        new Set(project.tracks.map((t) => t.uid)).size === 7 && project.tracks.every((t) => t.uid > 0),
        "Identifiants",
      );
      rack.check(assert);
      run("fxClose");
      document.querySelector(".ed-pad").click();
      assert(count() === initial - 1, "Pas");
      run("undo");
      assert(count() === initial, "Annulation");
      selectTrack(4);
      assert(!!document.querySelector(".ed-roll"), "Piano");
      switchMode("mixer");
      assert(document.querySelectorAll(".ed-strip").length === 8, "Console");
      mix.check(assert);
      run("theme");
      assert(document.body.classList.contains("light"), "Thème");
      run("add");
      assert(project.tracks.length === 8, "Ajout");
      run("undo");
      assert(project.tracks.length === 7, "Historique");
      switchMode("drums");
      selectTrack(4);
      project.master = 0;
      sync();
      seek(0);
      play(true);
      post("builtin");
      setTimeout(() => {
        assert(position > 0, "Transport WASAPI");
        assert(bank?.presets?.length === 4, "Chargement SF2");
        switchMode("drums");
        post("check", {
          ok: true,
          width: innerWidth,
          height: innerHeight,
          pads: all(".ed-pad").length,
          notes: count(),
          rows: all(".track").length,
          transport: position,
          sounds: bank.presets.length,
        });
      }, 650);
    };
    setTimeout(test, 600);
  }
})();
