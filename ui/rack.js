// Éditeur de la chaîne de plugins VST3 et CLAP.
window.createFluentRack = function (api) {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const dialog = $("rack");
  const limit = 16;
  const clamp = (n, min, max) => Math.min(max, Math.max(min, n));
  const percent = (v) => Math.round(v * 1000) / 10;
  const format = (v) => String(percent(v)).replace(".", ",") + " %";
  const label = (n) => String(n).padStart(2, "0");
  const normal = (s) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const field = (id, value) => {
    const el = $(id);
    if (el !== document.activeElement && !el.matches(":active")) el.value = value;
  };
  function node(parent, tag, cls, text) {
    const el = document.createElement(tag);
    el.className = cls;
    if (text !== undefined) el.textContent = text;
    parent.append(el);
    return el;
  }
  const glyph = (parent, name) => api.icon(node(parent, "span", "fx-glyph"), name);
  let slots = [],
    loading = false,
    missed = 0,
    bus = 0,
    asInstrument = false;
  let items = [],
    filtered = [],
    chosen = -1,
    scanning = false,
    filter = "all";
  const selected = new Map(),
    parameters = new Map();
  let point = null,
    dragging = null;
  let lastParam = "",
    chainKey = "",
    pendingTest = null;
  const chain = () => slots.filter((s) => s.bus === bus);
  const current = () => chain().find((s) => s.id === selected.get(bus));
  const effects = () => chain().filter((s) => !s.instrument);
  const parameter = () => current()?.params.find((p) => p.id === parameters.get(current().id));
  const instrument = (uid) =>
    slots.find((s) => s.bus === uid && s.instrument && s.connected && s.enabled && s.mix > 0);
  const hasSlots = (uid) => slots.some((s) => s.bus === uid);
  const destination = () => api.project().tracks.find((t) => t.uid === bus);
  const send = (type, data = {}) => {
    if (pendingTest) return pendingTest.push({ type, ...data });
    if (!window.checkMode) api.post(type, data);
  };
  function status(message, error = false) {
    if ($("fxStatus").textContent === message && $("fxStatus").classList.contains("err") === error) return;
    $("fxStatus").textContent = message;
    $("fxStatus").title = message;
    $("fxStatus").classList.toggle("err", error);
  }
  function error(message) {
    status(message, true);
  }
  function health(count) {
    missed = count ?? 0;
    if (!dialog.open || $("fxHealth").dataset.missed === String(missed)) return;
    $("fxHealth").dataset.missed = missed;
    $("fxHealth").textContent = missed
      ? missed + (missed === 1 ? " bloc en retard" : " blocs en retard")
      : "x64 · 48 kHz";
    $("fxHealth").classList.toggle("late", missed > 0);
  }
  function annotate() {
    const master = slots.filter((s) => s.bus === 0);
    const missing = master.filter((s) => !s.connected).length;
    $("fxLabel").textContent = missing
      ? missing + " à relier"
      : master.length
        ? master.length + (master.length === 1 ? " effet" : " effets")
        : "VST3 · CLAP";
    $("fx").classList.toggle(
      "selected",
      master.some((s) => s.connected && s.enabled),
    );
    $("fx").title =
      "Effets de sortie (Maj + F9)" + (master.length ? " · " + master.map((s) => s.name).join(" → ") : "");
    for (const row of document.querySelectorAll(".track[data-bus]")) {
      const entries = slots.filter((s) => s.bus === +row.dataset.bus);
      const synth = entries.find((s) => s.instrument);
      const b = row.querySelector(".track-fx"),
        name = row.querySelector(".name");
      b.classList.toggle(
        "selected",
        entries.some((s) => s.connected && s.enabled),
      );
      b.classList.toggle(
        "offline",
        entries.some((s) => !s.connected),
      );
      b.textContent = b.classList.contains("offline") ? "!" : synth ? "" : "FX";
      if (!b.textContent) api.icon(b, "piano");
      const names = entries.map((s) => s.name + (!s.connected ? " à relier" : s.enabled ? "" : " inactif"));
      b.title = ["Plugins de " + name.textContent, ...names].join(" · ");
      b.setAttribute("aria-label", b.title);
      if (synth) name.dataset.synth = synth.name;
      else delete name.dataset.synth;
    }
  }
  function reportMissing() {
    const n = slots.filter((s) => !s.connected).length;
    if (n) api.notify(n + (n === 1 ? " plugin à relier" : " plugins à relier") + " · F9", true);
  }
  function announce() {
    if (loading) return status("Chargement dans la passerelle x64…");
    if (scanning) return status("Recherche des plugins installés…");
    if (current() && !current().connected) return error("Plugin à relier · " + current().file);
    if (slots.length >= limit)
      return status("16 plugins sur 16 · Retire un module avant d’en ajouter un autre.");
    status("Utilise uniquement des plugins Windows x64 de confiance.");
  }

  // La recherche conserve l’index du catalogue hôte, indépendamment du filtre.
  function actions() {
    const hasInstrument = chain().some((s) => s.instrument);
    const audio = destination()?.instrument === "audio";
    if (bus === 0 || hasInstrument || audio) asInstrument = false;
    $("fxAsInstrument").disabled = bus === 0 || hasInstrument || audio || loading;
    $("fxAsInstrument").title =
      bus === 0
        ? "Choisis une piste pour y affecter un instrument."
        : audio
          ? "Une piste audio reçoit des effets."
          : hasInstrument
            ? "Retire l’instrument actuel avant de le remplacer."
            : "Ajouter un instrument virtuel";
    $("fxAsInstrument").setAttribute("aria-pressed", String(asInstrument));
    $("fxAsEffect").setAttribute("aria-pressed", String(!asInstrument));
    $("fxAsEffect").disabled = loading;
    $("fxAdd").textContent = asInstrument ? "Ajouter l’instrument" : "Ajouter l’effet";
    api.icon($("fxAdd"), "plus");
    $("fxBrowse").disabled = loading || slots.length >= limit;
    $("fxFind").disabled = $("fxBrowse").disabled;
    $("fxAdd").disabled = $("fxBrowse").disabled || !items[chosen] || scanning;
    $("fxUseItem").disabled = loading || !items[chosen] || scanning;
    $("fxUseItem").title = items[chosen]
      ? "Relier à " + items[chosen].path
      : "Sélectionne un plugin dans la bibliothèque";
    $("fxScan").disabled = scanning || loading;
    $("fxScan").classList.toggle("scanning", scanning);
    $("fxCancel").hidden = !loading;
  }
  function choose(index, reveal = false) {
    const list = $("fxResults");
    list.querySelector('[aria-selected="true"]')?.setAttribute("aria-selected", "false");
    chosen = index;
    const row = $("fxItem" + chosen);
    if (row) {
      row.setAttribute("aria-selected", "true");
      list.setAttribute("aria-activedescendant", row.id);
      if (reveal) row.scrollIntoView({ block: "nearest" });
    } else list.removeAttribute("aria-activedescendant");
    actions();
  }
  function results() {
    const list = $("fxResults"),
      query = normal($("fxSearch").value.trim());
    const rows = document.createDocumentFragment();
    filtered = [];
    items.forEach((item, index) => {
      if (filter !== "all" && item.format.toUpperCase() !== filter) return;
      if (!normal(item.name + " " + item.format + " " + item.path).includes(query)) return;
      filtered.push(index);
      const row = node(rows, "div", "fx-item");
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      row.id = "fxItem" + index;
      row.title = item.path;
      node(row, "span", "fx-text", item.name);
      node(row, "small", "fx-badge", item.format.toUpperCase());
      row.onclick = () => {
        choose(index);
        list.focus({ preventScroll: true });
      };
    });
    list.replaceChildren(rows);
    $("fxCount").textContent = scanning ? "…" : String(filtered.length);
    list.hidden = !filtered.length;
    $("fxLibEmpty").hidden = !!filtered.length;
    $("fxLibMessage").textContent = scanning
      ? "Recherche en cours…"
      : items.length
        ? "Aucun résultat"
        : "Aucun plugin détecté";
    $("fxLibHint").textContent = scanning
      ? "L’index se met à jour."
      : items.length
        ? "Modifie la recherche ou le format."
        : "Choisis un fichier ou relance la recherche.";
    choose(filtered.includes(chosen) ? chosen : (filtered[0] ?? -1), true);
  }
  function catalog(m) {
    const previous = items[chosen]?.path;
    items = m.items ?? [];
    scanning = !!m.scanning;
    chosen = items.findIndex((i) => i.path === previous);
    results();
    if (dialog.open) {
      draw();
      announce();
    }
  }
  function add(manual) {
    if (loading || slots.length >= limit || (!manual && $("fxAdd").disabled)) return;
    send("pluginAdd", { bus, instrument: asInstrument, ...(manual ? {} : { index: chosen }) });
  }
  $("fxSearch").oninput = results;
  $("fxSearch").onkeydown = (e) => {
    if (["ArrowDown", "Enter"].includes(e.key) && filtered.length) {
      e.preventDefault();
      $("fxResults").focus();
    }
  };
  for (const formatButton of dialog.querySelectorAll("[data-format]")) {
    formatButton.onclick = () => {
      filter = formatButton.dataset.format;
      for (const b of dialog.querySelectorAll("[data-format]"))
        b.setAttribute("aria-pressed", String(b === formatButton));
      results();
    };
  }
  $("fxResults").onkeydown = (e) => {
    const at = filtered.indexOf(chosen);
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: filtered.length - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      choose(filtered[clamp(to, 0, filtered.length - 1)], true);
    } else if (e.key === "Enter" && !e.repeat) {
      e.preventDefault();
      add(false);
    }
  };
  $("fxAsEffect").onclick = () => {
    asInstrument = false;
    actions();
  };
  $("fxAsInstrument").onclick = () => {
    asInstrument = true;
    actions();
  };
  $("fxScan").onclick = () => send("pluginScan");
  $("fxCancel").onclick = () => send("pluginCancel");
  $("fxAdd").onclick = () => add(false);
  $("fxBrowse").onclick = () => add(true);
  function focusLibrary() {
    if (!items.length && !scanning) $("fxBrowse").focus();
    else {
      $("fxSearch").focus();
      $("fxSearch").select();
    }
  }
  $("fxFind").onclick = () => (items.length ? focusLibrary() : add(true));

  function destinations() {
    const all = [new Option("Sortie principale", 0)];
    for (const [i, t] of api.project().tracks.entries()) {
      const count = slots.filter((s) => s.bus === t.uid).length;
      all.push(new Option(label(i + 1) + "   " + t.name + (count ? "   · " + count : ""), t.uid));
    }
    $("fxTarget").replaceChildren(...all);
    $("fxTarget").value = String(bus);
  }
  function signal() {
    const source = chain().find((s) => s.instrument),
      ordered = effects();
    if (source) ordered.unshift(source);
    if (!current()) selected.set(bus, ordered[0]?.id);
    const pos = effects().indexOf(current());
    $("fxUp").disabled = loading || pos <= 0;
    $("fxDown").disabled = loading || pos < 0 || pos === effects().length - 1;
    $("fxUsed").textContent = ordered.length + (ordered.length === 1 ? " module" : " modules");
    $("fxOutput").textContent = bus ? "Sortie principale" : "Sortie stéréo";
    const key = JSON.stringify([
      bus,
      selected.get(bus),
      loading,
      slots.length,
      destination()?.name,
      ordered.map((s) => [s.id, s.name, s.instrument, s.connected, s.enabled]),
    ]);
    if (key === chainKey) return;
    chainKey = key;
    const list = $("fxChain");
    const hadFocus = list.contains(document.activeElement);
    list.replaceChildren();
    if (!source) {
      const audio = destination()?.instrument === "audio";
      const input = node(list, bus && !audio ? "button" : "div", "fx-source fx-row");
      glyph(input, audio ? "mix" : bus ? "piano" : "mixer");
      const caption = node(input, "span", "fx-caption");
      node(caption, "small", "", audio ? "Fichier audio" : bus ? "Instrument intégré" : "Entrée");
      node(caption, "strong", "fx-text", destination()?.name ?? "Mixage des pistes");
      if (bus && !audio) {
        glyph(input, "plus");
        input.title = "Choisir un instrument virtuel";
        input.setAttribute("aria-label", input.title + " pour " + destination().name);
        input.disabled = loading || slots.length >= limit;
        input.onclick = () => {
          asInstrument = true;
          actions();
          focusLibrary();
        };
      }
    }
    for (const [i, s] of ordered.entries()) {
      const button = node(list, "button", "fx-slot fx-row");
      const active = s === current();
      button.dataset.slot = s.id;
      button.setAttribute("aria-pressed", String(active));
      button.classList.toggle("synth", s.instrument);
      button.classList.toggle("offline", !s.connected);
      button.classList.toggle("bypassed", !s.enabled);
      if (s.instrument) glyph(button, "piano");
      else node(button, "span", "fx-order", label(source ? i : i + 1));
      const caption = node(button, "span", "fx-caption");
      node(caption, "strong", "fx-text", s.name);
      node(
        caption,
        "small",
        "fx-text",
        (s.instrument ? "Instrument" : "Effet") +
          " · " +
          (!s.connected ? "À relier" : !s.enabled ? "Désactivé" : "Actif"),
      );
      node(button, "span", "fx-dot");
      button.title = s.file;
      button.onclick = () => {
        selected.set(bus, s.id);
        draw();
        announce();
      };
      button.onkeydown = (e) => {
        if (e.altKey || !["ArrowUp", "ArrowDown"].includes(e.key)) return;
        e.preventDefault();
        const next = ordered[i + (e.key === "ArrowUp" ? -1 : 1)];
        if (next) {
          selected.set(bus, next.id);
          draw();
          announce();
        }
      };
    }
    const append = node(list, "button", "fx-append", "Ajouter un effet");
    api.icon(append, "plus");
    append.disabled = loading || slots.length >= limit;
    append.onclick = () => {
      asInstrument = false;
      actions();
      focusLibrary();
    };
    const selectedButton = list.querySelector('[aria-pressed="true"]');
    if (hadFocus) (selectedButton ?? append).focus({ preventScroll: true });
    selectedButton?.scrollIntoView({ block: "nearest" });
  }
  function configure(mix, enabled) {
    const s = current();
    if (!s || loading) return;
    $("fxPercent").textContent = mix + " %";
    send("pluginSet", { id: s.id, mix, enabled });
  }
  $("fxUp").onclick = () => send("pluginMove", { id: current().id, direction: -1 });
  $("fxDown").onclick = () => send("pluginMove", { id: current().id, direction: 1 });
  $("fxMix").oninput = () =>
    configure(+$("fxMix").value, $("fxToggle").getAttribute("aria-pressed") === "true");
  $("fxToggle").onclick = () => {
    const enabled = $("fxToggle").getAttribute("aria-pressed") !== "true";
    $("fxToggle").setAttribute("aria-pressed", String(enabled));
    configure(+$("fxMix").value, enabled);
  };
  $("fxEdit").onclick = () => send("pluginEdit", { id: current().id });
  $("fxLink").onclick = () => send("pluginLink", { id: current().id });
  $("fxUseItem").onclick = () => send("pluginLink", { id: current().id, index: chosen });
  $("fxRemove").onclick = () => {
    const s = current();
    if (s && confirm("Retirer « " + s.name + " » et ses automatisations ?"))
      send("pluginRemove", { id: s.id });
  };
  function draw() {
    if (!dialog.open) return;
    signal();
    actions();
    const s = current();
    $("fxDetails").hidden = !s;
    $("fxEmpty").hidden = !!s;
    $("fxMix").disabled = !s || loading;
    if (!s) {
      lastParam = "";
      dragging = null;
      $("fxEmptyTitle").textContent = bus ? "Aucun plugin sur cette piste" : "Aucun effet de sortie";
      $("fxHint").textContent =
        destination()?.instrument === "audio"
          ? "Ajoute un effet au son du fichier audio."
          : bus
            ? "Choisis un instrument virtuel ou ajoute un effet au son de la piste."
            : "Les effets de cette chaîne traitent le mixage de toutes les pistes.";
      $("fxFind").textContent = items.length ? "Parcourir la bibliothèque" : "Choisir un fichier…";
      api.icon($("fxFind"), items.length ? "search" : "folder");
      return;
    }
    $("fxName").textContent = s.name;
    $("fxName").title = s.file;
    $("fxFormat").textContent = s.file.toLowerCase().endsWith(".clap") ? "CLAP" : "VST3";
    $("fxEdit").disabled = loading || !s.connected;
    $("fxRemove").disabled = $("fxLink").disabled = $("fxToggle").disabled = loading;
    $("fxToggle").textContent = s.enabled ? "Activé" : "Désactivé";
    api.icon($("fxToggle"), "power");
    $("fxToggle").setAttribute("aria-pressed", String(s.enabled));
    $("fxMix").title = s.instrument
      ? "0 % : son intégré · 100 % : instrument virtuel"
      : "0 % : son d’origine · 100 % : effet seul";
    field("fxMix", s.mix);
    $("fxPercent").textContent = $("fxMix").value + " %";
    $("fxOffline").hidden = s.connected;
    $("fxLost").textContent = "À relier · " + s.file;
    $("fxLost").title = s.file;
    $("fxNoParams").hidden = !!s.params.length;
    $("fxParamEditor").hidden = !s.params.length;
    if (!s.params.length) {
      lastParam = "";
      dragging = null;
      return;
    }
    if (!parameter()) parameters.set(s.id, s.params[0].id);
    const paramKey = JSON.stringify([s.id, s.params.map((p) => [p.id, p.name, !!p.points.length])]);
    if (paramKey !== $("fxParam").dataset.key) {
      $("fxParam").dataset.key = paramKey;
      $("fxParam").replaceChildren(
        ...s.params.map((p) => new Option(p.name + (p.points.length ? "   · Auto" : ""), p.id)),
      );
    }
    $("fxParam").value = String(parameter().id);
    automation();
  }
  $("fxTarget").onchange = () => {
    bus = +$("fxTarget").value;
    asInstrument = false;
    draw();
    announce();
  };
  $("fxParam").onchange = () => {
    const s = current();
    parameters.set(s.id, s.params[$("fxParam").selectedIndex].id);
    automation();
  };

  // Les pas sont absolus (0 à 1023), les coordonnées affichées commencent à 1.
  const barAt = (step) => Math.floor(step / 16) + 1;
  const stepAt = (step) => (step % 16) + 1;
  const end = (p) => Math.max(api.project().bars, barAt(p.points.at(-1)?.step ?? 0)) * 16 - 1;
  const atHead = () => clamp(Math.floor(api.position()), 0, api.project().bars * 16 - 1);
  function readAt(p, step) {
    const pts = p.points;
    if (!pts.length) return p.value;
    const i = pts.findIndex((v) => v.step > step);
    if (i < 0) return pts.at(-1).value;
    if (i === 0) return pts[0].value;
    const a = pts[i - 1],
      b = pts[i];
    return a.value + ((b.value - a.value) * (step - a.step)) / (b.step - a.step);
  }
  function cursor() {
    if (!dialog.open) return;
    $("fxTime").textContent = $("time").textContent;
    const p = parameter();
    if (!p) return;
    const step = clamp(api.position(), 0, end(p)),
      value = readAt(p, step);
    $("fxCursor").style.left = $("fxLive").style.left = (step / end(p)) * 100 + "%";
    $("fxLive").style.top = (1 - value) * 100 + "%";
    $("fxReadout").textContent = "Lecture  " + format(value);
  }
  function paint() {
    const p = parameter(),
      graph = $("fxGraph");
    if (!dialog.open || !p || !graph.clientWidth || !graph.clientHeight) return;
    const w = graph.clientWidth,
      h = graph.clientHeight,
      last = end(p);
    const x = (step) => +((w * step) / last).toFixed(2);
    const y = (value) => +(h * (1 - value)).toFixed(2);
    const coord = ({ step, value }) => x(step) + "," + y(value);
    const pts = dragging ? newPoints(dragging) : p.points;
    const value = pts[0]?.value ?? p.value;
    let markup = '<path class="fx-guide" d="M0 ' + h / 2 + "H" + w + '"/>';
    const ticks = $("fxTicks");
    ticks.replaceChildren();
    const interval = Math.max(1, Math.ceil((last + 1) / 16 / Math.max(1, Math.floor(w / 40))));
    for (let step = 0; step <= last; step += interval * 16) {
      if (step) markup += '<path class="fx-guide" d="M' + x(step) + " 0V" + h + '"/>';
      node(ticks, "span", "", label(barAt(step))).style.left = (step / last) * 100 + "%";
    }
    // Uniquement des coordonnées numériques dans le SVG. Les libellés des plugins restent en texte.
    const line = ["0," + y(value), ...pts.map(coord), w + "," + y(pts.at(-1)?.value ?? value)].join(" ");
    markup += '<polygon class="fx-fill" points="0,' + h + " " + line + " " + w + "," + h + '"/>';
    markup +=
      '<polyline class="fx-curve" points="' +
      line +
      '" ' +
      (pts.length ? "" : 'stroke-dasharray="5 4"') +
      "/>";
    for (const pt of pts) {
      const active = pt.step === (dragging?.step ?? point);
      markup +=
        '<circle cx="' +
        x(pt.step) +
        '" cy="' +
        y(pt.value) +
        '" r="' +
        (active ? 5 : 3.5) +
        '" class="' +
        (active ? "current" : "") +
        '"/>';
    }
    $("fxLines").innerHTML = markup;
    cursor();
  }
  new ResizeObserver(paint).observe($("fxGraph"));
  function fill(step, value) {
    $("fxBar").value = barAt(step);
    $("fxStep").value = stepAt(step);
    $("fxPointValue").value = percent(value);
  }
  function selectPoint(step, follow = false) {
    const p = parameter(),
      found = p.points.find((pt) => pt.step === step);
    point = found?.step ?? null;
    const where = point ?? atHead();
    fill(where, found?.value ?? readAt(p, where));
    $("fxPoints").value = point ?? "";
    $("fxDelete").disabled = point === null || loading;
    $("fxApply").textContent = point === null ? "Ajouter" : "Modifier";
    paint();
    if (follow) {
      $("fxPointValue").focus();
      $("fxPointValue").select();
    }
  }
  function automation() {
    const p = parameter(),
      pts = p.points;
    const key = current().id + "/" + p.id;
    const changed = key !== lastParam;
    const list = $("fxPoints");
    const pointKey = key + JSON.stringify(pts);
    $("fxPointsCount").textContent = pts.length + (pts.length === 1 ? " point" : " points");
    $("fxGraph").setAttribute(
      "aria-label",
      "Courbe de " +
        p.name +
        " · " +
        $("fxPointsCount").textContent +
        ". Modifiable dans les champs suivants.",
    );
    $("fxPointHint").textContent = pts.length
      ? "La courbe remplace la valeur fixe. Fais glisser un point ou modifie ses coordonnées."
      : "Clique sur la courbe pour ajouter un point ou utilise les champs ci-dessus.";
    for (const id of [
      "fxParam",
      "fxValue",
      "fxExact",
      "fxPoints",
      "fxAtHead",
      "fxApply",
      "fxPointValue",
      "fxBar",
      "fxStep",
    ])
      $(id).disabled = loading;
    if (changed) {
      lastParam = key;
      point = null;
      dragging = null;
    }
    field("fxExact", percent(p.value));
    field("fxValue", p.value);
    $("fxValue").setAttribute("aria-valuetext", format(p.value));
    if (changed || list.dataset.key !== pointKey) {
      list.dataset.key = pointKey;
      list.replaceChildren(
        new Option("Nouveau point", ""),
        ...pts.map(
          (pt) =>
            new Option(
              label(barAt(pt.step)) + "." + label(stepAt(pt.step)) + "   · " + format(pt.value),
              pt.step,
            ),
        ),
      );
      selectPoint(point);
    } else paint();
    $("fxDelete").disabled = point === null || loading;
  }
  function setParameter(p) {
    send("pluginParam", { id: current().id, param: p.id, value: p.value, points: p.points });
    draw();
  }
  function setBase(value) {
    const p = parameter();
    if (!p.points.length && +$("fxPointValue").value === percent(p.value)) {
      $("fxPointValue").value = percent(value);
    }
    p.value = value;
    setParameter(p);
  }
  $("fxValue").oninput = () => {
    setBase(+$("fxValue").value);
  };
  $("fxExact").onchange = () => {
    const p = parameter(),
      field = $("fxExact");
    if (!field.checkValidity() || !field.value) {
      field.value = percent(p.value);
      return;
    }
    setBase(+field.value / 100);
  };
  // Une modification dans l’éditeur natif peut arriver pendant que ce champ a le focus.
  $("fxExact").onblur = () => {
    const p = parameter();
    if (p) $("fxExact").value = percent(p.value);
  };
  $("fxPoints").onchange = () => selectPoint($("fxPoints").value === "" ? null : +$("fxPoints").value);
  $("fxAtHead").onclick = () => selectPoint(atHead(), true);
  function newPoints(pt) {
    const rest = parameter().points.filter((v) => v.step !== point && v.step !== pt.step);
    return [...rest, { step: pt.step, value: pt.value }].sort((a, b) => a.step - b.step);
  }
  function applyPoint(pt) {
    const p = parameter();
    if (p.points.some((v) => v.step === pt.step && pt.step !== point)) {
      error("Il existe déjà un point à ce pas. Sélectionne-le pour le modifier.");
      selectPoint(point);
      return;
    }
    p.points = newPoints(pt);
    point = pt.step;
    setParameter(p);
  }
  $("fxPointForm").onsubmit = (e) => {
    e.preventDefault();
    if (loading || !parameter()) return;
    applyPoint({
      step: (+$("fxBar").value - 1) * 16 + +$("fxStep").value - 1,
      value: +$("fxPointValue").value / 100,
    });
  };
  $("fxDelete").onclick = () => {
    const p = parameter();
    p.points = p.points.filter((v) => v.step !== point);
    point = null;
    setParameter(p);
  };
  const graph = $("fxGraph");
  function mousePoint(e) {
    const rect = graph.getBoundingClientRect();
    return {
      step: Math.round(clamp((e.clientX - rect.left) / rect.width, 0, 1) * end(parameter())),
      value: Math.round(clamp(1 - (e.clientY - rect.top) / rect.height, 0, 1) * 1000) / 1000,
    };
  }
  graph.onpointerdown = (e) => {
    if (e.button !== 0 || !e.isPrimary || loading) return;
    e.preventDefault();
    const p = parameter(),
      pt = mousePoint(e);
    const rect = graph.getBoundingClientRect();
    let closest,
      distance = 9;
    for (const v of p.points) {
      const d = Math.hypot(
        rect.left + (rect.width * v.step) / end(p) - e.clientX,
        rect.bottom - rect.height * v.value - e.clientY,
      );
      if (d < distance) {
        closest = v;
        distance = d;
      }
    }
    selectPoint(closest?.step ?? p.points.find((v) => v.step === pt.step)?.step ?? null);
    graph.setPointerCapture(e.pointerId);
    dragging = { ...(closest ?? pt), id: e.pointerId };
    fill(dragging.step, dragging.value);
    paint();
  };
  graph.onpointermove = (e) => {
    if (dragging?.id !== e.pointerId) return;
    Object.assign(dragging, mousePoint(e));
    fill(dragging.step, dragging.value);
    paint();
  };
  graph.onpointerup = (e) => {
    if (dragging?.id !== e.pointerId) return;
    const pt = dragging;
    dragging = null;
    if (
      loading ||
      parameter().points.some((v) => v.step === pt.step && v.value === pt.value && v.step === point)
    )
      selectPoint(point);
    else applyPoint(pt);
  };
  graph.onlostpointercapture = () => {
    if (dragging) {
      dragging = null;
      selectPoint(point);
    }
  };

  function accept(m) {
    const before = slots;
    slots = m.slots ?? [];
    loading = !!m.loading;
    health(m.missed);
    // Garder les sélections et la saisie lors d’un retour du moteur ou de l’éditeur natif.
    const structure =
      slots.length !== before.length ||
      slots.some((s, i) => {
        const old = before[i];
        return (
          s.id !== old.id ||
          s.bus !== old.bus ||
          s.name !== old.name ||
          s.enabled !== old.enabled ||
          s.connected !== old.connected
        );
      });
    if (structure) {
      for (const id of parameters.keys()) {
        if (!slots.some((s) => s.id === id)) parameters.delete(id);
      }
      for (const [uid, id] of selected) {
        if (!slots.some((s) => s.bus === uid && s.id === id)) selected.delete(uid);
      }
      const fresh = slots.find((s) => s.bus === bus && !before.some((old) => old.id === s.id));
      if (fresh && m.changed) selected.set(bus, fresh.id);
      if (dialog.open) destinations();
      annotate();
    }
    if (m.changed && !pendingTest) api.markDirty();
    if (dialog.open) {
      draw();
      if (m.error) error(m.error);
      else announce();
    } else if (m.error) api.notify(m.error, true);
  }
  function reset(saved) {
    selected.clear();
    parameters.clear();
    point = dragging = null;
    chainKey = lastParam = "";
    bus = 0;
    asInstrument = false;
    accept(saved ?? {});
  }
  function open(uid) {
    api.releaseKeys();
    bus = uid;
    if (!destination()) bus = 0;
    asInstrument = false;
    destinations();
    if (!dialog.open) dialog.showModal();
    results();
    draw();
    cursor();
    health(missed);
    announce();
  }
  $("fxPlay").onclick = () => api.play(!api.playing());
  $("fxClose").onclick = () => dialog.close();
  dialog.addEventListener("keydown", (e) => {
    if (e.key === "F9") {
      e.preventDefault();
      if (!e.repeat) dialog.close();
    } else if (e.ctrlKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      $("fxSearch").focus();
      $("fxSearch").select();
    } else if (e.altKey && !e.target.closest("select,input") && ["ArrowUp", "ArrowDown"].includes(e.key)) {
      e.preventDefault();
      $(e.key === "ArrowUp" ? "fxUp" : "fxDown").click();
    } else if (e.code === "Space" && !e.target.closest("button,select,input")) {
      e.preventDefault();
      if (!e.repeat) $("fxPlay").click();
    }
  });

  // --check utilise des réponses en mémoire, sans charger de module ni ouvrir de sélecteur.
  function check(assert) {
    const uid = api.project().tracks[0].uid;
    const original = { items, scanning };
    pendingTest = [];
    try {
      catalog({
        items: [
          { name: "A", format: "VST3", path: "a.vst3" },
          { name: "B", format: "CLAP", path: "b.clap" },
        ],
      });
      open(uid);
      $("fxAsInstrument").click();
      dialog.querySelector('[data-format="CLAP"]').click();
      $("fxAdd").click();
      const sent = pendingTest.at(-1);
      assert(
        sent?.type === "pluginAdd" && sent.instrument && sent.bus === uid && sent.index === 1,
        "Catalogue et bus",
      );
      accept({
        slots: [
          {
            id: 1,
            bus: uid,
            instrument: true,
            name: "B",
            file: "b.clap",
            enabled: true,
            connected: true,
            mix: 100,
            params: [
              {
                id: 0,
                name: "Gain",
                value: 0.5,
                points: [
                  { step: 0, value: 0 },
                  { step: 16, value: 1 },
                ],
              },
            ],
          },
        ],
      });
      assert(
        $("fxAsInstrument").disabled && instrument(uid) && readAt(parameter(), 8) === 0.5,
        "Instrument et interpolation",
      );
      $("fxBar").value = 1;
      $("fxStep").value = 9;
      $("fxPointValue").value = 25;
      $("fxApply").click();
      const msg = pendingTest.at(-1);
      assert(
        msg?.type === "pluginParam" && msg.points[1]?.step === 8 && msg.points[1].value === 0.25,
        "Ajout d’un point",
      );
      $("fxDelete").click();
      assert(pendingTest.at(-1).points.length === 2, "Suppression d’un point");
    } finally {
      dialog.querySelector('[data-format="all"]').click();
      reset();
      catalog(original);
      pendingTest = null;
    }
  }
  return {
    instrument,
    hasSlots,
    annotate,
    cursor,
    reset,
    open,
    accept,
    catalog,
    health,
    error,
    reportMissing,
    check,
  };
};
