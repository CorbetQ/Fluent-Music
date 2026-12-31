// Mixage, fichiers audio et export.
window.createFluentMix = function (api) {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const dialog = $("mixDialog"),
    content = $("mxBody"),
    exp = $("exportDialog");
  const clamp = (n, low, high) => Math.min(high, Math.max(low, n));
  const decimal = (n, digits = 1) => n.toFixed(digits).replace(".", ",");
  const pad = (n) => String(n).padStart(2, "0");
  const place = (step) => pad(Math.floor(step / 16) + 1) + "." + pad((step % 16) + 1);
  const defaults = (object, values) => {
    for (const [k, v] of Object.entries(values)) object[k] ??= v;
    return object;
  };
  const strip = (s = {}) =>
    defaults(s, {
      gain: 1,
      pan: 0,
      mute: false,
      eq: false,
      low: 0,
      mid: 0,
      high: 0,
      comp: false,
      threshold: -18,
      ratio: 4,
    });
  // Les tranches suivent les identifiants des pistes, y compris après annulation ou import.
  function normalize(p) {
    const m = defaults((p.mix ??= {}), {
      tracks: [],
      groups: [],
      buses: [],
      reverb: 0.65,
      decay: 1.6,
      delay: 0.55,
      time: 320,
      feedback: 0.35,
    });
    const byId = new Map(m.tracks.map((t) => [t.uid, t]));
    m.tracks = p.tracks.map((t) => {
      if (t.instrument === "audio") defaults(t, { offset: 0, peaks: [] });
      const channel = defaults(byId.get(t.uid) ?? { uid: t.uid }, {
        group: 0,
        bus: 0,
        sends: [0, 0],
        curves: [[], []],
      });
      channel.strip = strip(channel.strip);
      return channel;
    });
    for (let i = 0; i < 4; i++) {
      const group = (m.groups[i] ??= { bus: 0 });
      group.bus ??= 0;
      group.strip = strip(group.strip);
      m.buses[i] = strip(m.buses[i]);
    }
    defaults((p.mastering ??= {}), {
      enabled: false,
      trim: 0,
      eq: false,
      low: 0,
      mid: 0,
      high: 0,
      multi: false,
      thresholds: [-20, -20, -20],
      ratio: 3,
      limiter: false,
      ceiling: -1,
    });
  }
  function node(parent, tag, cls = "", text) {
    const el = document.createElement(tag);
    el.className = cls;
    if (text !== undefined) el.textContent = text;
    parent.append(el);
    return el;
  }
  const box = (p, cls, text) => node(p, "div", cls, text);
  const row = (p) => box(p, "mx-row");
  const grow = (p) => node(p, "span", "grow");
  const title = (p, text) => node(p, "strong", "mx-label", text);
  const hint = (p, text) => node(p, "small", "mx-hint", text);
  function button(parent, text, action, cls = "", name) {
    const b = node(parent, "button", cls, text);
    b.type = "button";
    if (name) {
      b.title = name;
      b.setAttribute("aria-label", name);
    }
    b.onclick = action;
    return b;
  }
  function number(parent, name, min, max, step, value) {
    const input = node(parent, "input");
    Object.assign(input, { type: "number", min, max, step, value, required: true });
    input.setAttribute("aria-label", name);
    return input;
  }
  function pressed(b, on) {
    b.setAttribute("aria-pressed", String(on));
  }
  function historyState() {
    $("mxUndo").disabled = $("undo").disabled;
    $("mxRedo").disabled = $("redo").disabled;
  }
  function commit(fn) {
    api.mutate(fn);
    historyState();
  }
  // Les glissières appliquent les réglages pendant le geste et créent une seule entrée d’historique.
  function control(
    parent,
    object,
    key,
    label,
    min,
    max,
    step,
    unit = "",
    scale = 1,
    onInput,
    description = label,
  ) {
    const line = box(parent, "mx-control");
    const name = node(line, "label", "", label);
    const slider = node(line, "input");
    const read = () => +(object[key] * scale).toFixed(4);
    Object.assign(slider, { type: "range", min, max, step, value: read() });
    slider.setAttribute("aria-label", description);
    slider.dataset.param = String(key);
    const exact = number(line, description + " " + unit, min, max, step, read());
    node(line, "span", "mx-unit", unit);
    name.onclick = () => slider.focus();
    let active = false;
    const describe = () => {
      const val = String(read()).replace(".", ",") + " " + unit;
      const desc =
        key === "gain" || key === "reverb" || key === "delay" ? val + " · " + api.db(object[key]) : val;
      slider.setAttribute("aria-valuetext", desc);
      line.title = description + " · " + desc;
    };
    const write = (value) => {
      object[key] = value / scale;
      describe();
      onInput?.();
    };
    describe();
    slider.oninput = () => {
      if (!active) api.begin();
      active = true;
      exact.value = slider.value;
      write(+slider.value);
      api.live();
    };
    const finish = () => {
      if (!active) return;
      active = false;
      api.changed();
      historyState();
    };
    slider.onchange = slider.onblur = slider.onpointercancel = finish;
    exact.onchange = () => {
      if (!exact.checkValidity()) {
        exact.value = read();
        return;
      }
      if (+exact.value === read()) return;
      slider.value = exact.value;
      commit(() => write(+exact.value));
    };
    exact.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        exact.blur();
      }
    };
  }
  const gain = (parent, s, key = "gain", label = "Gain") =>
    control(parent, s, key, label, 0, 150, 1, "%", 100);
  const ratio = (parent, s) => control(parent, s, "ratio", "Ratio", 1, 20, 0.1, ": 1");
  function toggle(parent, obj, key, label, update) {
    const b = button(
      parent,
      "",
      () => {
        commit(() => {
          obj[key] = !obj[key];
        });
        draw();
        update?.();
      },
      "mx-toggle",
      label,
    );
    const draw = () => {
      pressed(b, obj[key]);
      b.textContent = key === "mute" ? (obj[key] ? "Muet" : "Son") : obj[key] ? "Activé" : "Désactivé";
      api.icon(b, key === "mute" ? "sound" : "power");
    };
    draw();
    return b;
  }
  function card(parent, label, obj, key) {
    const body = box(parent, "mx-card");
    const head = row(body);
    title(head, label);
    grow(head);
    if (obj) toggle(head, obj, key, key === "mute" ? "Couper la tranche" : "Activer " + label);
    return body;
  }
  const bands = [
    ["low", "Graves"],
    ["mid", "Médiums"],
    ["high", "Aigus"],
  ];
  function equalizer(parent, s) {
    const eq = card(parent, "Égaliseur", s, "eq");
    for (const [key, label] of bands) control(eq, s, key, label, -12, 12, 0.1, "dB");
  }
  function compressor(parent, s) {
    const comp = card(parent, "Compresseur", s, "comp");
    control(comp, s, "threshold", "Seuil", -60, 0, 0.1, "dB");
    ratio(comp, s);
  }
  function routeSelect(parent, obj, key, label) {
    const wrapper = node(parent, "label", "mx-route-select", label);
    const select = node(wrapper, "select");
    select.id = key === "group" ? "mxGroup" : "mxBus";
    const options = [key === "group" ? "Aucun" : "Sortie", 1, 2, 3, 4];
    options.forEach((v, i) => select.add(new Option(i ? label + " " + v : v, i)));
    select.value = obj[key];
    select.onchange = () => {
      commit(() => {
        obj[key] = +select.value;
      });
      render(select.id);
    };
    return select;
  }
  let view = "strips",
    channel = "",
    sendIndex = 0,
    tick = null;
  function allChannels() {
    const p = api.project(),
      m = p.mix;
    return [
      ...p.tracks.map((t, i) => ({
        key: "t" + t.uid,
        name: t.name,
        i,
        kind: "Pistes",
        route: m.tracks[i],
        s: m.tracks[i].strip,
        color: api.color(i),
      })),
      ...m.groups.map((g, i) => ({
        key: "g" + i,
        name: "Groupe " + (i + 1),
        i,
        kind: "Groupes",
        route: g,
        s: g.strip,
        color: "#a6a4ff",
      })),
      ...m.buses.map((b, i) => ({
        key: "b" + i,
        name: "Bus " + (i + 1),
        i,
        kind: "Bus",
        s: b,
        color: "#65c9d4",
      })),
    ];
  }
  function goChannel(key) {
    view = "strips";
    channel = key;
    render("mxSelected");
  }
  const routeKey = (c) =>
    c.route?.group ? "g" + (c.route.group - 1) : c.route?.bus ? "b" + (c.route.bus - 1) : "";
  function strips() {
    const all = allChannels(),
      target = all.find((c) => c.key === channel) ?? all[0];
    channel = target.key;
    const nav = node(content, "nav", "mx-nav");
    nav.setAttribute("aria-label", "Choisir une tranche");
    let prev = "";
    for (const [i, c] of all.entries()) {
      if (prev !== c.kind) {
        node(nav, "strong", "mx-caption", c.kind);
        prev = c.kind;
      }
      const b = button(nav, "", () => goChannel(c.key), "mx-nav-item");
      b.style.setProperty("--track", c.color);
      node(b, "i", "", pad(c.i + 1));
      node(b, "span", "mx-ellipsis", c.name);
      const to = routeKey(c);
      node(b, "small", "", to ? to[0].toUpperCase() + (+to[1] + 1) : "→");
      pressed(b, c === target);
      b.tabIndex = c === target ? 0 : -1;
      if (c === target) b.id = "mxSelected";
      b.onkeydown = (e) => {
        const index = { ArrowUp: i - 1, ArrowDown: i + 1, Home: 0, End: all.length - 1 }[e.key];
        if (index !== undefined) {
          e.preventDefault();
          goChannel(all[clamp(index, 0, all.length - 1)].key);
        }
      };
    }
    const main = box(content, "mx-columns");
    const head = box(main, "mx-row mx-strip-head");
    const marker = node(head, "i", "mx-marker");
    marker.style.background = target.color;
    const caption = title(head, target.name);
    caption.title = target.name;
    grow(head);
    const t = target.route;
    if (t?.uid) routeSelect(head, t, "group", "Groupe");
    if (t && !t.group) routeSelect(head, t, "bus", "Bus");
    if (t?.group) {
      const out = api.project().mix.groups[t.group - 1].bus;
      hint(head, out ? "→ Bus " + out : "→ Sortie");
    } else if (!t) hint(head, "→ Sortie principale");
    if (t?.uid) {
      const fx = button(head, "FX", () => api.rack(t.uid), "mx-outline", "Plugins de cette piste (F9)");
      api.icon(fx, "plugin");
    }
    const column = box(main, "mx-col");
    const level = card(column, "Tranche", target.s, "mute");
    gain(level, target.s);
    control(
      level,
      target.s,
      "pan",
      "Pan.",
      -100,
      100,
      1,
      "%",
      100,
      undefined,
      "Panoramique · gauche −100, droite +100",
    );
    equalizer(column, target.s);
    compressor(column, target.s);
    const right = box(main, "mx-col mx-secondary");
    if (t?.uid) return sends(right, t);
    const members = card(right, "Entrées");
    const sources = all.filter((s) => routeKey(s) === channel);
    if (!sources.length)
      hint(members, "Aucune entrée. Choisis cette destination dans le routage d’une piste.");
    for (const source of sources) {
      const b = button(members, "", () => goChannel(source.key), "mx-source");
      const dot = node(b, "i", "mx-marker");
      dot.style.background = source.color;
      node(b, "span", "mx-ellipsis", source.name);
      grow(b);
      hint(b, "→");
    }
    const route = card(right, "Trajet du signal");
    const flow = [target.name];
    if (t?.bus) flow.push("Bus " + t.bus);
    flow.push("Sortie principale");
    node(route, "strong", "mx-route", flow.join("  →  "));
  }
  const sendNames = ["Réverb.", "Délai"];
  function sends(column, t) {
    const levels = card(column, "Départs");
    const setup = button(levels.firstChild, "Retours →", () => switchView("returns"), "mx-link");
    setup.title = "Régler la réverbération et le délai";
    const curve = box(column, "mx-card mx-curve");
    const head = row(curve);
    title(head, "Automatisation");
    grow(head);
    const switcher = box(head, "mx-switch");
    const live = node(curve, "div", "mx-live");
    const info = node(live, "span");
    const readout = node(live, "strong");
    const plot = box(curve, "mx-plot");
    const graph = box(plot, "mx-graph");
    graph.setAttribute("role", "img");
    graph.setAttribute("aria-label", "Automatisation de départ, modifiable sous le graphique");
    const line = box(graph, "mx-line");
    const cursor = box(graph, "mx-cursor");
    const ticks = box(plot, "mx-ticks");
    const tools = row(curve);
    const list = node(tools, "select");
    list.id = "mxPoints";
    list.setAttribute("aria-label", "Point à modifier");
    const at = button(
      tools,
      "À la tête",
      () => select(position(), true),
      "mx-outline",
      "Préparer un point à la position de lecture",
    );
    api.icon(at, "pin");
    const remove = button(tools, "", () => save(null), "mx-outline", "Supprimer le point");
    remove.id = "mxDelete";
    api.icon(remove, "bin");
    const form = node(curve, "form", "mx-form");
    const bar = number(node(form, "label", "", "Mesure"), "Mesure", 1, 64, 1, 1);
    const step = number(node(form, "label", "", "Pas"), "Pas", 1, 16, 1, 1);
    const value = number(
      node(form, "label", "", "Niveau %"),
      "Niveau du départ, en pourcentage",
      0,
      100,
      0.1,
      0,
    );
    const apply = node(form, "button", "primary", "Ajouter");
    bar.id = "mxBar";
    step.id = "mxStep";
    value.id = "mxValue";
    apply.id = "mxApply";
    const message = hint(curve, "");
    message.setAttribute("role", "status");
    const pts = () => t.curves[sendIndex];
    const last = () => Math.max(api.project().bars, Math.floor((pts().at(-1)?.step ?? 0) / 16) + 1) * 16 - 1;
    const position = () => clamp(Math.floor(api.position()), 0, last());
    function read(pos) {
      const points = pts();
      if (!points.length) return t.sends[sendIndex];
      const i = points.findIndex((p) => p.step > pos);
      if (i === -1) return points.at(-1).value;
      if (i === 0) return points[0].value;
      const a = points[i - 1],
        b = points[i];
      return a.value + ((b.value - a.value) * (pos - a.step)) / (b.step - a.step);
    }
    let active = null,
      drag = null;
    function fill(s, v) {
      bar.value = Math.floor(s / 16) + 1;
      step.value = (s % 16) + 1;
      value.value = Math.round(v * 1000) / 10;
    }
    function select(s, focus = false) {
      const point = pts().find((p) => p.step === s);
      active = point?.step ?? null;
      list.value = active ?? "";
      remove.disabled = active === null;
      apply.textContent = point ? "Modifier" : "Ajouter";
      fill(active ?? position(), point?.value ?? read(position()));
      message.textContent = pts().length
        ? "La courbe remplace le niveau fixe du départ."
        : "Clique sur le graphique ou saisis un point.";
      paint();
      if (focus) {
        value.focus();
        value.select();
      }
    }
    function upsert(p) {
      const next = pts().filter((v) => v.step !== active && v.step !== p?.step);
      if (p) next.push({ step: p.step, value: p.value });
      return next.sort((a, b) => a.step - b.step);
    }
    function save(p) {
      if (p && p.step !== active && pts().some((v) => v.step === p.step)) {
        select(active);
        message.textContent = "Ce pas existe déjà. Sélectionne le point pour le modifier.";
        return;
      }
      commit(() => {
        t.curves[sendIndex] = upsert(p);
      });
      options(p?.step);
    }
    function options(s) {
      list.replaceChildren(
        new Option("Nouveau point", ""),
        ...pts().map((p) => new Option(place(p.step) + "   · " + decimal(p.value * 100) + " %", p.step)),
      );
      info.textContent = pts().length + (pts().length === 1 ? " point" : " points");
      select(s);
    }
    tick = () => {
      cursor.style.left = clamp(api.position() / last(), 0, 1) * 100 + "%";
      readout.textContent = decimal(read(api.position()) * 100) + " %";
    };
    function paint() {
      const data = drag ? upsert(drag) : pts();
      const x = (step) => (step / last()) * 100,
        y = (value) => (1 - value) * 100;
      const path = [
        [0, data[0]?.value ?? t.sends[sendIndex]],
        ...data.map((p) => [p.step, p.value]),
        [last(), data.at(-1)?.value ?? t.sends[sendIndex]],
      ]
        .map(([step, v]) => x(step) + "," + y(v))
        .join(" ");
      line.innerHTML =
        '<svg aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none"><polygon points="0,100 ' +
        path +
        ' 100,100"/><polyline points="' +
        path +
        '" vector-effect="non-scaling-stroke" ' +
        (data.length ? "" : 'stroke-dasharray="4 3"') +
        "/></svg>";
      for (const p of data) {
        const dot = node(line, "i", p.step === (drag?.step ?? active) ? "chosen" : "");
        dot.style.left = x(p.step) + "%";
        dot.style.top = y(p.value) + "%";
      }
      const stride = 16 * Math.max(1, Math.ceil((last() + 1) / 128));
      ticks.replaceChildren();
      for (let i = 0; i <= last(); i += stride)
        node(ticks, "span", "", pad(i / 16 + 1)).style.left = x(i) + "%";
      graph.style.backgroundSize = x(stride) + "% 100%";
      tick();
    }
    list.onchange = () => select(list.value === "" ? null : +list.value);
    form.onsubmit = (e) => {
      e.preventDefault();
      save({ step: (+bar.value - 1) * 16 + (+step.value - 1), value: +value.value / 100 });
    };
    function coords(e) {
      const r = graph.getBoundingClientRect();
      return {
        step: Math.round(clamp((e.clientX - r.left) / r.width, 0, 1) * last()),
        value: Math.round(clamp((r.bottom - e.clientY) / r.height, 0, 1) * 1000) / 1000,
      };
    }
    graph.onpointerdown = (e) => {
      if (!e.isPrimary || e.button !== 0) return;
      e.preventDefault();
      const r = graph.getBoundingClientRect(),
        pt = coords(e);
      let near,
        distance = 9;
      for (const p of pts()) {
        const d = Math.hypot(
          e.clientX - r.left - (r.width * p.step) / last(),
          r.bottom - e.clientY - r.height * p.value,
        );
        if (d < distance) {
          near = p;
          distance = d;
        }
      }
      select(near?.step ?? pt.step);
      graph.setPointerCapture(e.pointerId);
      drag = { ...(near ?? pt), id: e.pointerId };
      fill(drag.step, drag.value);
      paint();
    };
    graph.onpointermove = (e) => {
      if (drag?.id !== e.pointerId) return;
      Object.assign(drag, coords(e));
      fill(drag.step, drag.value);
      paint();
    };
    graph.onpointerup = (e) => {
      if (drag?.id !== e.pointerId) return;
      const p = drag;
      drag = null;
      if (p.step === active && read(active) === p.value) select(active);
      else save(p);
    };
    graph.onlostpointercapture = () => {
      if (drag) {
        drag = null;
        select(active);
      }
    };
    for (const [i, name] of sendNames.entries()) {
      const b = button(switcher, name, () => {
        sendIndex = i;
        [...switcher.children].forEach((el, k) => pressed(el, k === i));
        options();
      });
      pressed(b, i === sendIndex);
      control(levels, t.sends, i, name, 0, 100, 0.1, "%", 100, () => {
        if (i === sendIndex && !pts().length) {
          value.value = Math.round(t.sends[i] * 1000) / 10;
          paint();
        }
      });
    }
    options();
  }
  function returns() {
    const p = api.project(),
      m = p.mix;
    const col = box(content, "mx-col");
    const verb = card(col, "Réverbération");
    gain(verb, m, "reverb", "Retour");
    control(verb, m, "decay", "Durée", 0.1, 5, 0.1, "s");
    const delay = card(col, "Délai");
    gain(delay, m, "delay", "Retour");
    control(delay, m, "time", "Temps", 30, 1000, 1, "ms");
    control(delay, m, "feedback", "Réinjection", 0, 90, 1, "%", 100);
    hint(
      col,
      "Les deux retours rejoignent la sortie principale. Règle la quantité envoyée depuis chaque piste.",
    );
    const sends = box(content, "mx-card mx-table");
    title(sends, "Départs par piste");
    for (const [i, t] of m.tracks.entries()) {
      const r = box(sends, "mx-send-row");
      const pick = button(
        r,
        "",
        () => goChannel("t" + t.uid),
        "mx-source",
        "Régler les départs de " + p.tracks[i].name,
      );
      node(pick, "i", "mx-marker").style.background = api.color(i);
      node(pick, "span", "mx-ellipsis", p.tracks[i].name);
      for (const [j, name] of sendNames.entries()) {
        const level = button(
          r,
          name + "   " + (t.curves[j].length ? "Auto" : decimal(t.sends[j] * 100, 0) + " %"),
          () => {
            sendIndex = j;
            goChannel("t" + t.uid);
          },
          "mx-outline",
          name + " de " + p.tracks[i].name,
        );
        if (t.curves[j].length) level.classList.add("automated");
      }
    }
  }
  function mastering() {
    const m = api.project().mastering;
    let detail;
    const head = box(content, "mx-row mx-strip-head");
    title(head, "Sortie principale");
    const state = hint(head, "");
    const update = () => {
      state.textContent = m.enabled ? "Traitement actif" : "Traitement désactivé";
      content.classList.toggle("mastering-on", m.enabled);
      if (detail)
        detail.textContent = m.enabled
          ? "Le limiteur agit sur les échantillons. La crête vraie (dBTP) peut dépasser le plafond."
          : "Active le mastering pour entendre ces réglages. Ils restent enregistrés dans le projet.";
    };
    grow(head);
    const fx = button(head, "Plugins", () => api.rack(0), "mx-outline", "Plugins de sortie (Maj + F9)");
    api.icon(fx, "plugin");
    const enable = toggle(head, m, "enabled", "Activer le mastering", update);
    enable.id = "mxEnable";
    const left = box(content, "mx-col");
    const right = box(content, "mx-col");
    const input = card(left, "Niveau d’entrée");
    control(input, m, "trim", "Gain", -12, 12, 0.1, "dB");
    equalizer(left, m);
    const comp = card(right, "Compresseur multibande", m, "multi");
    for (const [i, [, name]] of bands.entries())
      control(comp, m.thresholds, i, name, -60, 0, 0.1, "dB", 1, undefined, "Seuil · " + name);
    ratio(comp, m);
    const limiter = card(right, "Limiteur", m, "limiter");
    control(limiter, m, "ceiling", "Plafond", -12, 0, 0.1, "dB");
    detail = hint(left, "");
    update();
    hint(
      right,
      "Réinitialise les mesures avant de relire le morceau pour comparer la sonie intégrée et les crêtes.",
    );
  }
  function render(focus) {
    const scroll = content.querySelector(".mx-nav")?.scrollTop ?? 0;
    tick = null;
    content.replaceChildren();
    content.className = "mx-" + view;
    for (const b of dialog.querySelectorAll("[data-view]")) pressed(b, b.dataset.view === view);
    if (view === "strips") strips();
    else if (view === "returns") returns();
    else mastering();
    const nav = content.querySelector(".mx-nav");
    if (nav) {
      nav.scrollTop = scroll;
      $("mxSelected").scrollIntoView({ block: "nearest" });
    }
    if (focus) $(focus)?.focus({ preventScroll: true });
    historyState();
    cursor();
  }
  function switchView(which) {
    view = which;
    render(dialog.querySelector('[data-view="' + which + '"]').id);
  }
  function open(which = "strips", i = api.index()) {
    api.releaseKeys();
    $("mxError").hidden = true;
    channel = "t" + api.project().tracks[i].uid;
    sendIndex = 0;
    dialog.showModal();
    switchView(which);
    if (which === "strips") $("mxSelected").focus({ preventScroll: true });
    meter();
  }
  for (const b of dialog.querySelectorAll("[data-view]")) b.onclick = () => switchView(b.dataset.view);
  let readings = [-120, -120, -120];
  function meter(values) {
    if (values?.length === 3) readings = values;
    if (!dialog.open) return;
    ["mxMoment", "mxIntegrated", "mxPeak"].forEach((id, i) => {
      const el = $(id),
        v = readings[i];
      el.textContent = v <= -120 ? "−∞" : decimal(v);
      el.parentElement.style.setProperty("--reading", clamp(1 + v / (i === 2 ? 36 : 60), 0, 1) * 100 + "%");
      el.parentElement.classList.toggle("over", i === 2 && v >= 0);
    });
  }
  function cursor() {
    const marker = $("mxAudioHead");
    if (marker) marker.style.left = clamp(api.position() / (api.project().bars * 16), 0, 1) * 100 + "%";
    if (!dialog.open) return;
    $("mxTime").textContent = $("time").textContent;
    const playing = api.playing();
    if ($("mxPlay").dataset.playing !== String(playing)) {
      $("mxPlay").dataset.playing = String(playing);
      $("mxPlay").textContent = playing ? "Pause" : "Lecture";
      api.icon($("mxPlay"), playing ? "pause" : "play");
    }
    tick?.();
  }
  function history(redo) {
    const focus = content.contains(document.activeElement);
    api.history(redo);
    render(
      focus
        ? view === "strips"
          ? "mxSelected"
          : dialog.querySelector('[data-view="' + view + '"]').id
        : null,
    );
  }
  function error(message) {
    $("mxError").textContent = message;
    $("mxError").hidden = false;
  }
  $("mxUndo").onclick = () => history(false);
  $("mxRedo").onclick = () => history(true);
  $("mxPlay").onclick = () => api.play(!api.playing());
  $("mxReset").onclick = () => {
    if (!window.checkMode) api.post("meterReset");
    meter([-120, -120, -120]);
  };
  $("mxClose").onclick = () => dialog.close();
  dialog.addEventListener("keydown", (e) => {
    const key = e.key.toLowerCase();
    if (key === "f10" || key === "f9") {
      e.preventDefault();
      if (e.repeat) return;
      if (key === "f10") dialog.close();
      else if (e.shiftKey || view === "mastering") api.rack(0);
      else
        api.rack(
          view === "strips" && channel.startsWith("t")
            ? +channel.slice(1)
            : api.project().tracks[api.index()].uid,
        );
    } else if (e.ctrlKey && (key === "z" || key === "y") && !e.target.matches('input[type="number"]')) {
      e.preventDefault();
      history(key === "y" || e.shiftKey);
    } else if (e.code === "Space" && !e.target.closest("button,input,select")) {
      e.preventDefault();
      if (!e.repeat) $("mxPlay").click();
    }
  });

  // Les médias restent à 48 kHz. Leur position est enregistrée en doubles croches.
  const rate = 48000;
  const audioEnd = (t) => t.offset + (t.frames * api.project().bpm) / (rate * 15);
  function extend(t) {
    const p = api.project();
    p.bars = clamp(Math.ceil(audioEnd(t) / 16), p.bars, 64);
  }
  function waveform(t, start, end, width, height, color = "currentColor") {
    const points = t.peaks ?? [];
    if (!points.length) return "";
    const first = Math.floor(start * points.length),
      last = Math.ceil(end * points.length);
    const step = Math.max(1, Math.ceil((last - first) / width));
    const coords = [];
    for (let i = first; i < last; i += step) {
      let peak = 0;
      for (let j = i; j < Math.min(last, i + step); j++) peak = Math.max(peak, Math.abs(points[j] ?? 0));
      const x = ((i - first) * width) / (last - first);
      const amp = clamp(peak, 0, 1) * height * 0.5;
      coords.push([x, amp], [Math.min(width, x + (step * width) / (last - first)), amp]);
    }
    const d = (list, sign) =>
      list.map(([x, amp]) => x.toFixed(2) + "," + (height / 2 + sign * amp).toFixed(2)).join(" ");
    const path = d(coords, 1) + " " + d(coords.reverse(), -1);
    return (
      '<polygon fill="' +
      color +
      '" points="' +
      path +
      '"/><path stroke="' +
      color +
      '" d="M0 ' +
      height / 2 +
      "H" +
      width +
      '"/>'
    );
  }
  function audioCell(cell, t, m) {
    const start = m * 16,
      end = audioEnd(t),
      a = Math.max(start, t.offset),
      b = Math.min(start + 16, end);
    const desc = t.name + ", mesure " + (m + 1) + (a < b ? ", clip audio" : ", vide");
    cell.title = desc;
    cell.setAttribute("aria-label", desc);
    if (a >= b) return;
    const clip = box(cell, "clip mx-clip");
    clip.style.left = ((a - start) / 16) * 100 + "%";
    clip.style.right = ((start + 16 - b) / 16) * 100 + "%";
    node(clip, "small", "", t.name);
    const svg = waveform(t, (a - t.offset) / (end - t.offset), (b - t.offset) / (end - t.offset), 96, 24);
    clip.insertAdjacentHTML(
      "beforeend",
      '<svg aria-hidden="true" viewBox="0 0 96 24" preserveAspectRatio="none">' + svg + "</svg>",
    );
  }
  function editAudio(root, t) {
    root.replaceChildren();
    const host = box(root, "mx-audio");
    const p = api.project(),
      steps = p.bars * 16;
    const tools = row(host);
    const marker = node(tools, "i", "mx-marker");
    marker.style.background = api.color(api.index());
    const name = title(tools, t.name);
    name.title = t.name;
    hint(tools, decimal(t.frames / rate, 2) + " s · 48 kHz");
    grow(tools);
    if (audioEnd(t) > steps) hint(tools, "Fin hors projet");
    const play = button(
      tools,
      "Écouter",
      () => {
        api.seek(t.offset);
        api.play(true);
      },
      "mx-outline",
      "Lire à partir du début du clip",
    );
    api.icon(play, "play");
    const body = box(host, "mx-wave");
    body.style.setProperty("--width", 100 / p.bars + "%");
    const start = t.offset / steps,
      stop = Math.min(1, audioEnd(t) / steps);
    const display = box(body, "mx-wave-content");
    display.style.left = start * 100 + "%";
    display.style.width = (stop - start) * 100 + "%";
    display.style.color = api.color(api.index());
    const wave = waveform(t, 0, ((stop - start) * steps) / (audioEnd(t) - t.offset), 1450, 130);
    if (wave)
      display.innerHTML =
        '<svg preserveAspectRatio="none" viewBox="0 0 1450 130" aria-hidden="true">' + wave + "</svg>";
    else display.textContent = "Aperçu indisponible";
    body.onclick = (e) => {
      const rect = body.getBoundingClientRect();
      api.seek(clamp(Math.floor(((e.clientX - rect.left) * steps) / rect.width), 0, steps - 1));
    };
    box(body, "mx-cursor").id = "mxAudioHead";
    cursor();
    const controls = row(host);
    const label = node(controls, "label", "", "Décalage");
    const offset = node(controls, "input");
    Object.assign(offset, { type: "range", min: 0, max: 1023, step: 1, value: t.offset, id: "mxOffset" });
    label.htmlFor = offset.id;
    const numberField = number(controls, "Décalage en doubles croches", 0, 1023, 1, t.offset);
    numberField.id = "mxOffsetExact";
    hint(controls, "pas");
    const location = hint(controls, "");
    const locate = (s) => {
      const text = "Mesure " + (Math.floor(s / 16) + 1) + " · Pas " + ((s % 16) + 1);
      location.textContent = text;
      offset.setAttribute("aria-valuetext", text);
    };
    locate(t.offset);
    const set = (input) => {
      if (!input.checkValidity()) {
        input.value = t.offset;
        return;
      }
      if (+input.value === t.offset) return;
      api.mutate(() => {
        t.offset = +input.value;
        extend(t);
      });
      $(input.id)?.focus({ preventScroll: true });
    };
    offset.oninput = () => {
      numberField.value = offset.value;
      locate(+offset.value);
    };
    offset.onchange = () => set(offset);
    numberField.onchange = () => set(numberField);
  }
  function exportDescription() {
    const separate = exp.querySelector("input:checked").value === "stems";
    $("exSummary").textContent = separate
      ? "Un WAV par piste et deux retours distincts, tous alignés au début du projet. Le mastering, les plugins de sortie et les égaliseurs et compresseurs des groupes et bus sont exclus."
      : "Un fichier stéréo avec le mixage, les retours, les plugins actifs et le mastering s’il est activé.";
  }
  function openExport() {
    api.releaseKeys();
    const p = api.project();
    $("exInfo").textContent =
      p.tracks.length +
      " piste" +
      (p.tracks.length > 1 ? "s" : "") +
      "  ·  " +
      p.bars +
      " mesure" +
      (p.bars > 1 ? "s" : "") +
      "  ·  " +
      decimal((p.bars * 240) / p.bpm) +
      " s  ·  48 kHz";
    exportDescription();
    exp.showModal();
    exp.querySelector("input:checked").focus();
  }
  $("exFormats").onchange = exportDescription;
  $("exFormats").onkeydown = (e) => {
    if (e.key === "Enter" && !e.repeat) {
      e.preventDefault();
      $("exSave").click();
    }
  };
  $("exCancel").onclick = $("exClose").onclick = () => exp.close();
  $("exSave").onclick = () => {
    const format = exp.querySelector("input:checked").value;
    exp.close();
    if (!window.checkMode) api.post("wav", { project: api.project(), format });
  };

  function check(assert) {
    const p = () => api.project();
    assert(
      p().mix.tracks.length === p().tracks.length &&
        p().mix.buses.length === 4 &&
        p().mix.groups.length === 4,
      "Tranches de mixage",
    );
    document.querySelector(".ed-openmix").click();
    assert(dialog.open && $("mxBus"), "Mixage depuis la console");
    $("mxGroup").value = "1";
    $("mxGroup").dispatchEvent(new Event("change"));
    assert(p().mix.tracks[0].group === 1 && !$("mxBus"), "Routage par groupe");
    $("mxStep").value = 5;
    $("mxValue").value = 25;
    $("mxApply").click();
    assert(
      p().mix.tracks[0].curves[0][0]?.step === 4 && p().mix.tracks[0].curves[0][0].value === 0.25,
      "Courbe de départ",
    );
    $("mxReturns").click();
    assert(content.querySelectorAll(".mx-send-row").length === p().tracks.length, "Retours");
    $("mxMaster").click();
    $("mxEnable").click();
    assert(p().mastering.enabled, "Mastering");
    history(false);
    history(true);
    assert(p().mastering.enabled, "Rétablir le mastering");
    history(false);
    history(false);
    history(false);
    assert(
      !p().mastering.enabled && p().mix.tracks[0].group === 0 && !p().mix.tracks[0].curves[0].length,
      "Annuler le mixage",
    );
    dialog.close();
    const cell = document.createElement("button");
    audioCell(cell, { name: "Test", frames: rate, offset: 8, peaks: [0, 0.5, 1, 0] }, 0);
    assert(cell.querySelector("svg") && cell.firstChild.style.left === "50%", "Forme d’onde");
    openExport();
    assert(exp.querySelectorAll("input").length === 6, "Formats d’export");
    exp.close();
  }
  return {
    normalize,
    open,
    openExport,
    meter,
    cursor,
    audioEnd,
    extend,
    waveform,
    audioCell,
    editAudio,
    check,
    error,
    refresh: render,
  };
};
