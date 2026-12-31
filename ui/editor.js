// Éditeurs locaux de la mesure. L'application conserve le projet et l'historique.
(() => {
  "use strict";
  const STEPS = 16;
  const drumMidi = { kick: 36, snare: 38, hat: 42 };
  const pitches = ["Do", "Do♯", "Ré", "Ré♯", "Mi", "Fa", "Fa♯", "Sol", "Sol♯", "La", "La♯", "Si"];
  const pitchText = (n) => pitches[n % 12] + (Math.floor(n / 12) - 1);
  const clamp = (n, low, high) => Math.min(high, Math.max(low, n));
  const db = (v) => (v > 0 ? (20 * Math.log10(v)).toFixed(1).replace(".", ",") : "−∞") + " dB";
  const panText = (v) =>
    Math.abs(v) < 0.005 ? "Centre" : (v < 0 ? "G " : "D ") + Math.round(Math.abs(v) * 100);
  let mounted,
    lastStep = -1,
    pianoState,
    mixerLeft = 0,
    rhythmTop = 0;

  function node(parent, tag, cls, label) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (label !== undefined) n.textContent = label;
    parent.append(n);
    return n;
  }
  const box = (p, cls, text) => node(p, "div", cls, text);
  function button(parent, cls, label, title, action, id) {
    const b = node(parent, "button", cls, label);
    b.type = "button";
    b.title = title;
    b.setAttribute("aria-label", title);
    if (id) b.dataset.edId = id;
    b.addEventListener("click", action);
    return b;
  }
  function iconButton(parent, path, title, action, id) {
    const b = button(parent, "ed-icon", "", title, action, id);
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    const line = document.createElementNS(svg.namespaceURI, "path");
    line.setAttribute("d", path);
    svg.append(line);
    b.append(svg);
    return b;
  }
  function refocus(id) {
    if (!id) return;
    requestAnimationFrame(() => {
      const el = mounted?.host.querySelector('[data-ed-id="' + id + '"]');
      if (el && !el.disabled) el.focus({ preventScroll: true });
    });
  }
  function commit(api, change, id) {
    api.begin();
    change();
    api.changed();
    refocus(id);
  }
  function range(parent, cls, title, id, min, max, step, read, format, write, api, reset) {
    const el = node(parent, "input", cls);
    el.type = "range";
    el.min = min;
    el.max = max;
    el.step = step;
    el.value = read();
    el.dataset.edId = id;
    el.setAttribute("aria-label", title);
    function describe() {
      el.title = title + " · " + format(el.valueAsNumber);
      el.setAttribute("aria-valuetext", format(el.valueAsNumber));
    }
    let active = false;
    const update = () => {
      if (read() === el.valueAsNumber) return;
      if (!active) {
        api.begin();
        active = true;
      }
      write(el.valueAsNumber);
      describe();
    };
    const finish = () => {
      if (!active) return;
      active = false;
      api.changed();
      refocus(id);
    };
    describe();
    el.addEventListener("input", update);
    el.addEventListener("change", finish);
    el.addEventListener("blur", finish);
    el.addEventListener("pointercancel", finish);
    el.addEventListener("dblclick", () => {
      el.value = reset;
      update();
      finish();
    });
    el.addEventListener("keydown", (e) => {
      if (/^(Arrow|Page|Home|End)/.test(e.key)) e.stopPropagation();
    });
    return el;
  }
  function level(parent, api, target, key, name, vertical) {
    const id = "gain-" + key;
    const val = node(parent, "output", "ed-db", db(target.get()));
    return range(
      parent,
      vertical ? "ed-fader" : "ed-volume",
      "Volume · " + name,
      id,
      0,
      1.5,
      0.01,
      target.get,
      db,
      (v) => {
        target.set(v);
        val.textContent = db(v);
      },
      api,
      1,
    );
  }
  function trackLevel(parent, api, track, i, vertical) {
    level(
      parent,
      api,
      {
        get: () => track.volume,
        set: (v) => {
          track.volume = v;
        },
      },
      i,
      track.name,
      vertical,
    );
  }
  function mixer(host, api) {
    const project = api.project;
    const channels = box(host, "ed-channels");
    function strip(t, i) {
      const master = i === -1;
      const item = box(
        channels,
        "ed-strip" + (master ? " ed-master" : "") + (api.trackIndex === i ? " ed-selected" : ""),
      );
      item.style.setProperty("--ed-track", master ? "var(--accent)" : api.color(i));
      if (master) {
        box(item, "ed-strip-name", "Master");
        button(item, "ed-openmix", "Mastering", "Ouvrir le mastering", () => api.openMix("mastering"));
        level(
          item,
          api,
          {
            get: () => project.master,
            set: (v) => {
              project.master = v;
            },
          },
          "main",
          "Master",
          true,
        );
        return;
      }
      const head = button(
        item,
        "ed-strip-name",
        t.name,
        "Sélectionner " + t.name,
        () => {
          api.selectTrack(i);
          refocus("pick-" + i);
        },
        "pick-" + i,
      );
      head.setAttribute("aria-pressed", i === api.trackIndex);
      const switches = box(item, "ed-switches");
      for (const [k, label, title] of [
        ["mute", "M", "Couper"],
        ["solo", "S", "Solo"],
      ]) {
        const id = k + i;
        const b = button(
          switches,
          "ed-" + k,
          label,
          title + " · " + t.name,
          () =>
            commit(
              api,
              () => {
                t[k] = !t[k];
              },
              id,
            ),
          id,
        );
        b.setAttribute("aria-pressed", !!t[k]);
      }
      button(switches, "ed-openmix", "Mix", "Tranche de mixage de " + t.name, () => api.openMix("strips", i));
      trackLevel(item, api, t, i, true);
      const ctrl = box(item, "ed-pan");
      const val = node(ctrl, "output", "", panText(t.pan));
      range(
        ctrl,
        "",
        "Panoramique · " + t.name,
        "pan-" + i,
        -1,
        1,
        0.01,
        () => t.pan,
        panText,
        (v) => {
          t.pan = v;
          val.textContent = panText(v);
        },
        api,
        0,
      );
    }
    project.tracks.forEach(strip);
    strip(null, -1);
    channels.scrollLeft = mixerLeft;
    channels.addEventListener("scroll", () => {
      mixerLeft = channels.scrollLeft;
    });
  }
  function barControls(parent, api) {
    const ctrl = box(parent, "ed-bars");
    const go = (delta) => {
      api.setBar(api.bar + delta);
      refocus(delta < 0 ? "prev" : "next");
    };
    iconButton(ctrl, "M15 5l-7 7 7 7", "Mesure précédente", () => go(-1), "prev").disabled = api.bar === 0;
    const select = node(ctrl, "select", "ed-bar-select");
    select.setAttribute("aria-label", "Mesure à éditer");
    select.dataset.edId = "bar";
    for (let i = 0; i < api.project.bars; i++) {
      select.add(new Option("Mesure " + (i + 1), i, false, i === api.bar));
    }
    select.onchange = () => {
      api.setBar(Number(select.value));
      refocus("bar");
    };
    iconButton(ctrl, "M9 5l7 7-7 7", "Mesure suivante", () => go(1), "next").disabled =
      api.bar >= api.project.bars - 1;
  }
  function ruler(parent) {
    const ticks = box(parent, "ed-ruler");
    ticks.setAttribute("aria-hidden", "true");
    for (let k = 0; k < STEPS; k++) node(ticks, "span", "", k % 4 === 0 ? k / 4 + 1 : "·");
  }
  function inspector(host, api, track) {
    const side = box(host, "ed-inspector");
    const title = box(side, "ed-instrument", track.name);
    title.title = track.name;
    const info = box(side, "ed-info");
    const row = (label, text) => {
      node(info, "span", "", label);
      return node(info, "output", "", text);
    };
    const a = row("Début", String(api.bar + 1) + ".1.1");
    const b = row("Durée", "1 mesure");
    const d = row("Grille", "1/16");
    const volume = box(side, "ed-side-gain");
    node(volume, "strong", "", "Volume");
    trackLevel(volume, api, track, api.trackIndex, false);
    return (note) => {
      const pos = note ? note.step : api.bar * STEPS;
      a.textContent = [Math.floor(pos / 16) + 1, Math.floor((pos % 16) / 4) + 1, (pos % 4) + 1].join(".");
      b.textContent = note ? note.length + " pas" : "1 mesure";
      d.previousElementSibling.textContent = note ? "Vélocité" : "Grille";
      d.textContent = note ? note.velocity : "1/16";
    };
  }
  function drums(main, api, start) {
    const header = box(main, "ed-tools");
    barControls(header, api);
    box(header, "ed-help", "Clic pour activer ou retirer un pas");
    box(header, "ed-badge", "16 pas · 4 temps");
    const rows = box(main, "ed-beats");
    ruler(rows);
    let count = 0;
    api.project.tracks.forEach((t, i) => {
      if (!Object.hasOwn(drumMidi, t.instrument)) return;
      count++;
      const row = box(rows, "ed-beat-row");
      row.style.setProperty("--ed-track", api.color(i));
      const pitch = drumMidi[t.instrument];
      button(
        row,
        "ed-drum-name",
        t.name,
        "Écouter · " + t.name,
        () => api.audition(i, pitch, 100),
        "listen-" + i,
      );
      for (let k = 0; k < STEPS; k++) {
        const step = start + k;
        const note = t.notes.find((n) => n.step === step);
        const id = "hit-" + i + "-" + k;
        const hit = button(
          row,
          "ed-pad",
          "",
          t.name + " · pas " + (k + 1),
          () => {
            commit(
              api,
              () => {
                if (note) t.notes = t.notes.filter((n) => n.step !== step);
                else t.notes.push({ step, length: 1, pitch, velocity: 100 });
              },
              id,
            );
            if (!note) api.audition(i, pitch, 100);
          },
          id,
        );
        hit.setAttribute("aria-pressed", !!note);
        hit.dataset.tick = k;
        hit.onkeydown = (e) => {
          if (!e.key.startsWith("Arrow")) return;
          e.preventDefault();
          e.stopPropagation();
          const target =
            e.key === "ArrowUp"
              ? row.previousElementSibling
              : e.key === "ArrowDown"
                ? row.nextElementSibling
                : row;
          const x = e.key === "ArrowLeft" ? k - 1 : e.key === "ArrowRight" ? k + 1 : k;
          target?.querySelector('[data-tick="' + x + '"]')?.focus();
        };
      }
    });
    if (!count) {
      box(
        rows,
        "ed-empty",
        "Ajoutez une piste de grosse caisse, de caisse claire ou de charleston pour créer un rythme.",
      );
      return;
    }
    rows.scrollTop = rhythmTop;
    rows.onscroll = () => {
      rhythmTop = rows.scrollTop;
    };
    const pads = rows.querySelectorAll(".ed-pad");
    let previous = -1;
    mounted.tick = (pos) => {
      const now = Math.floor(pos - start);
      if (now === previous) return;
      previous = now;
      pads.forEach((b) => b.classList.toggle("ed-now", Number(b.dataset.tick) === now));
    };
  }
  function piano(main, api, track, start, describe) {
    const count = 12,
      end = start + STEPS;
    const inBar = (n) => n.step < end && n.step + n.length > start;
    const suggested = drumMidi[track.instrument] ?? (track.instrument === "bass" ? 36 : 60);
    if (pianoState?.track !== track || pianoState.start !== start) {
      const first = track.notes.find((n) => inBar(n) && n.step >= start) || track.notes.find(inBar);
      const pitch = first?.pitch ?? suggested;
      pianoState = {
        track,
        start,
        bottom: clamp(pitch - 3, 0, 128 - count),
        selected: null,
        column: 0,
        pitch,
      };
    }
    const state = pianoState;
    if (!track.notes.includes(state.selected)) state.selected = null;
    const hear = (n) => api.audition(api.trackIndex, n.pitch, n.velocity);
    const toolbar = box(main, "ed-tools");
    barControls(toolbar, api);
    const down = iconButton(toolbar, "M5 8l7 7 7-7", "Descendre d’une octave", () => shift(-12), "down");
    const bounds = node(toolbar, "span", "ed-bounds");
    const up = iconButton(toolbar, "M5 16l7-7 7 7", "Monter d’une octave", () => shift(12), "up");
    const hint = box(toolbar, "ed-help", "Clic pour écrire · glisser pour déplacer · bord droit pour étirer");
    hint.title = "Clic droit ou Suppr pour retirer une note. Flèches pour naviguer, Entrée pour écrire.";
    const trash = iconButton(
      toolbar,
      "M4 6h16M9 6V3h6v3m-9 0 1 15h10l1-15m-8 4v7m4-7v7",
      "Supprimer la note sélectionnée",
      () => remove(state.selected),
      "trash",
    );
    const grid = box(main, "ed-keys");
    const legend = box(grid, "ed-key-label", "1/16");
    legend.setAttribute("aria-label", "Grille à la double croche");
    ruler(grid);
    const keys = box(grid, "ed-key-list");
    const notes = box(grid, "ed-roll");
    notes.tabIndex = 0;
    notes.dataset.edId = "cursor";
    notes.setAttribute("role", "application");
    notes.setAttribute(
      "aria-label",
      "Grille de notes · flèches pour naviguer, Entrée pour écrire, Suppr pour effacer",
    );
    const live = node(main, "span", "ed-live");
    live.setAttribute("aria-live", "polite");
    box(grid, "ed-vel-label", "Vélocité");
    const velocity = box(grid, "ed-vel");
    const head = box(grid, "ed-head");
    mounted.tick = (pos) => {
      head.hidden = pos < start || pos >= end || !Number.isFinite(pos);
      if (!head.hidden) head.style.left = ((pos - start) / STEPS) * 100 + "%";
    };
    const pct = (n) => (n * 100) / STEPS + "%";
    function shift(delta) {
      state.bottom = clamp(state.bottom + delta, 0, 128 - count);
      state.pitch = clamp(state.pitch + delta, state.bottom, state.bottom + count - 1);
      state.selected = null;
      render();
    }
    function remove(n) {
      if (!n || !track.notes.includes(n)) return;
      commit(
        api,
        () => {
          track.notes.splice(track.notes.indexOf(n), 1);
          state.selected = null;
        },
        "cursor",
      );
    }
    function collision(n, skip) {
      return track.notes.some((other) => other !== skip && other.pitch === n.pitch && other.step === n.step);
    }
    function save(original, n) {
      if (collision(n, original)) {
        render();
        live.textContent = "Une note occupe déjà ce pas.";
        return;
      }
      const edited = original || n;
      const id = "note-" + (original ? track.notes.indexOf(original) : track.notes.length);
      commit(
        api,
        () => {
          if (original) Object.assign(original, n);
          else track.notes.push(n);
          state.selected = edited;
          state.pitch = n.pitch;
          state.column = clamp(n.step - start, 0, 15);
          if (n.pitch < state.bottom) state.bottom = n.pitch;
          if (n.pitch >= state.bottom + count) state.bottom = n.pitch - count + 1;
        },
        id,
      );
    }
    function select(n) {
      state.selected = n;
      if (n) {
        state.pitch = n.pitch;
        state.column = clamp(n.step - start, 0, 15);
      }
      describe(n);
      trash.disabled = !n;
      main
        .querySelectorAll("[data-note-index]")
        .forEach((b) => b.setAttribute("aria-pressed", n === track.notes[Number(b.dataset.noteIndex)]));
    }
    function moveFocus(e, n) {
      if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        e.stopPropagation();
        remove(n);
        return;
      }
      if (!e.key.startsWith("Arrow")) return;
      e.preventDefault();
      e.stopPropagation();
      const delta = e.key === "ArrowRight" || e.key === "ArrowUp" ? 1 : -1;
      const horizontal = e.key === "ArrowLeft" || e.key === "ArrowRight";
      const edit = { ...n };
      if (horizontal && e.shiftKey)
        edit.length = clamp(n.length + delta, 1, api.project.bars * STEPS - n.step);
      else if (horizontal)
        edit.step = clamp(n.step + delta, 0, Math.min(end - 1, api.project.bars * STEPS - n.length));
      else if (e.shiftKey) edit.velocity = clamp(n.velocity + delta * 5, 1, 127);
      else edit.pitch = clamp(n.pitch + delta, 0, 127);
      if (!inBar(edit) || !Object.keys(edit).some((k) => edit[k] !== n[k])) return;
      if (!collision(edit, n)) hear(edit);
      save(n, edit);
    }
    function cursorCell() {
      const cursor = notes.querySelector(".ed-cursor");
      cursor.style.left = pct(state.column);
      cursor.style.top = ((state.bottom + count - 1 - state.pitch) * 100) / count + "%";
      live.textContent = pitchText(state.pitch) + " · pas " + (state.column + 1);
    }
    notes.addEventListener("keydown", (e) => {
      if (e.target !== notes) return;
      const direction = { ArrowUp: [0, 1], ArrowDown: [0, -1], ArrowRight: [1, 0], ArrowLeft: [-1, 0] }[
        e.key
      ];
      if (!direction && !["Enter", "Delete", "Backspace"].includes(e.key)) return;
      e.preventDefault();
      e.stopPropagation();
      if (direction) {
        state.column = clamp(state.column + direction[0], 0, 15);
        state.pitch = clamp(state.pitch + direction[1], 0, 127);
        const bottom = clamp(state.bottom, state.pitch - count + 1, state.pitch);
        if (bottom !== state.bottom) {
          state.bottom = bottom;
          render();
        }
        select(null);
        cursorCell();
        return;
      }
      const n = { step: start + state.column, pitch: state.pitch, length: 1, velocity: 100 };
      const i = track.notes.findIndex((x) => x.pitch === n.pitch && x.step === n.step);
      if (e.key !== "Enter") return remove(track.notes[i]);
      if (i !== -1) {
        select(track.notes[i]);
        hear(track.notes[i]);
        refocus("note-" + i);
      } else {
        hear(n);
        save(null, n);
      }
    });
    grid.addEventListener(
      "wheel",
      (e) => {
        if (e.ctrlKey || !e.deltaY || drag) return;
        e.preventDefault();
        shift(Math.sign(e.deltaY) * (e.shiftKey ? -12 : -1));
      },
      { passive: false },
    );
    function position(el, n) {
      const left = Math.max(0, n.step - start);
      const length = Math.min(STEPS, n.step + n.length - start) - left;
      el.style.left = "calc(" + pct(left) + " + 1px)";
      el.style.width = "calc(" + pct(length) + " - 2px)";
      el.style.top = ((state.bottom + count - n.pitch - 1) * 100) / count + "%";
      el.style.setProperty("--ed-strength", 46 + n.velocity * 0.42 + "%");
    }
    function render() {
      keys.replaceChildren();
      notes.replaceChildren();
      velocity.replaceChildren();
      bounds.textContent = pitchText(state.bottom) + " – " + pitchText(state.bottom + count - 1);
      up.disabled = state.bottom === 128 - count;
      down.disabled = state.bottom === 0;
      for (let k = 0; k < count; k++) {
        const pitch = state.bottom + count - 1 - k;
        const black = pitches[pitch % 12].includes("♯");
        button(
          keys,
          black ? "ed-black" : "ed-white",
          pitch % 12 ? "" : pitchText(pitch),
          "Écouter " + pitchText(pitch),
          () => hear({ pitch, velocity: 100 }),
        );
        box(notes, black ? "ed-key-row ed-dark-row" : "ed-key-row");
      }
      box(notes, "ed-cursor");
      cursorCell();
      const shown = track.notes.filter(
        (n) => inBar(n) && n.pitch >= state.bottom && n.pitch < state.bottom + count,
      );
      const byStep = new Map();
      for (const n of shown) {
        if (!byStep.has(n.step)) byStep.set(n.step, []);
        byStep.get(n.step).push(n);
      }
      track.notes.forEach((n, idx) => {
        if (!inBar(n) || n.pitch < state.bottom || n.pitch >= state.bottom + count) return;
        const label =
          pitchText(n.pitch) +
          " · pas " +
          ((n.step % 16) + 1) +
          " · durée " +
          n.length +
          " · vélocité " +
          n.velocity;
        const rect = button(
          notes,
          "ed-note",
          "",
          label,
          (e) => {
            if (e.detail === 0) {
              select(n);
              hear(n);
            }
          },
          "note-" + idx,
        );
        rect.dataset.noteIndex = idx;
        rect.onfocus = () => select(n);
        rect.onkeydown = (e) => moveFocus(e, n);
        rect.title += " · Flèches pour déplacer · Maj + ←/→ pour étirer · Maj + ↑/↓ pour la vélocité";
        if (n.step + n.length <= end) node(rect, "span", "ed-resize");
        position(rect, n);
        if (n.step < start) return;
        const group = byStep.get(n.step);
        const v = button(
          velocity,
          "ed-velocity",
          "",
          label,
          (e) => {
            if (e.detail === 0) {
              select(n);
              hear(n);
            }
          },
          "vel-" + idx,
        );
        v.dataset.noteIndex = idx;
        v.style.left = pct(n.step - start + group.indexOf(n) / group.length);
        v.style.width = pct(1 / group.length);
        v.style.setProperty("--ed-height", (n.velocity / 127) * 100 + "%");
        v.onfocus = () => select(n);
        v.onkeydown = (e) => {
          if (!["ArrowDown", "ArrowUp"].includes(e.key)) return;
          e.preventDefault();
          e.stopPropagation();
          const value = clamp(n.velocity + (e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 10 : 1), 1, 127);
          if (value !== n.velocity)
            commit(
              api,
              () => {
                n.velocity = value;
              },
              "vel-" + idx,
            );
        };
      });
      select(state.selected);
    }
    let drag;
    const cell = (e) => {
      const r = notes.getBoundingClientRect();
      return {
        step: start + clamp(Math.floor(((e.clientX - r.left) * STEPS) / r.width), 0, 15),
        pitch:
          state.bottom +
          count -
          1 -
          clamp(Math.floor(((e.clientY - r.top) * count) / r.height), 0, count - 1),
      };
    };
    function move(e) {
      if (!drag || drag.pointer !== e.pointerId) return;
      const { original, el, edit, kind, from } = drag;
      const point = cell(e);
      if (kind === "velocity") {
        const r = velocity.getBoundingClientRect();
        edit.velocity = clamp(Math.round(((r.bottom - e.clientY) / r.height) * 127), 1, 127);
        el.style.setProperty("--ed-height", (edit.velocity / 127) * 100 + "%");
      } else if (kind === "move") {
        edit.step = clamp(
          original.step + point.step - from.step,
          Math.max(0, start - original.length + 1),
          Math.min(end - 1, api.project.bars * STEPS - original.length),
        );
        if (edit.pitch !== point.pitch) hear({ ...edit, pitch: point.pitch });
        edit.pitch = point.pitch;
      } else if (kind === "resize") {
        edit.length = Math.max(1, point.step - original.step + 1);
      } else {
        edit.step = Math.min(from.step, point.step);
        edit.length = Math.abs(point.step - from.step) + 1;
      }
      if (kind !== "velocity") position(el, edit);
      describe(edit);
    }
    grid.addEventListener("contextmenu", (e) => {
      if (!notes.contains(e.target) && !velocity.contains(e.target)) return;
      e.preventDefault();
      if (drag) return;
      const b = e.target.closest("[data-note-index]");
      if (b) remove(track.notes[Number(b.dataset.noteIndex)]);
    });
    grid.addEventListener("pointerdown", (e) => {
      if (drag || e.button !== 0 || !e.isPrimary) return;
      const vel = velocity.contains(e.target);
      if (!vel && !notes.contains(e.target)) return;
      let el = e.target.closest("[data-note-index]");
      if (!el && vel) return;
      e.preventDefault();
      const from = cell(e);
      const original = el ? track.notes[Number(el.dataset.noteIndex)] : null;
      const edit = original ? { ...original } : { ...from, length: 1, velocity: 100 };
      const kind = vel ? "velocity" : !original ? "new" : e.target.closest(".ed-resize") ? "resize" : "move";
      if (!el) el = box(notes, "ed-note");
      if (original) el.focus({ preventScroll: true });
      select(original);
      el.classList.add("ed-drag");
      drag = { pointer: e.pointerId, original, edit, from, el, kind };
      grid.setPointerCapture(e.pointerId);
      move(e);
      hear(edit);
    });
    grid.addEventListener("pointermove", move);
    grid.addEventListener("pointerup", (e) => {
      if (!drag || drag.pointer !== e.pointerId) return;
      move(e);
      const { original, edit, el } = drag;
      drag = null;
      el.classList.remove("ed-drag");
      if (!original || Object.keys(edit).some((k) => edit[k] !== original[k])) save(original, edit);
    });
    grid.addEventListener("lostpointercapture", (e) => {
      if (!drag || drag.pointer !== e.pointerId) return;
      drag = null;
      render();
    });
    render();
  }
  window.editorPlayhead = (step) => {
    lastStep = step;
    mounted?.tick?.(step);
  };
  window.drawEditor = (root, api) => {
    root.replaceChildren();
    const host = box(root, "fm-ed");
    mounted = { host };
    const track = api.project.tracks[api.trackIndex];
    if (api.mode === "mixer") return mixer(host, api);
    if (track?.instrument === "audio" && api.mode !== "drums") return api.editAudio(root, track);
    if (!track) {
      box(host, "ed-empty", "Sélectionnez une piste à éditer.");
      return;
    }
    host.style.setProperty("--ed-track", api.color(api.trackIndex));
    const describe = inspector(host, api, track);
    const main = box(host, "ed-main");
    if (api.mode === "drums") drums(main, api, api.bar * STEPS);
    else piano(main, api, track, api.bar * STEPS, describe);
    mounted.tick?.(lastStep);
  };
})();
