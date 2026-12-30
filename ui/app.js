// Draws what the app's background half has found. It holds no state worth keeping.
const call = (name, args) => window.__TAURI__.core.invoke(name, args);
const $ = (id) => document.getElementById(id);

// Text always goes in as text, so nothing read from the PC can act as markup.
function h(tag, props = {}, ...kids) {
  const [name, ...classes] = tag.split('.');
  const el = document.createElement(name);
  if (classes.length) el.className = classes.join(' ');
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) el[k] = v;
    else if (v === true) el.setAttribute(k, '');
    else if (v !== false && v != null) el.setAttribute(k, v);
  }
  el.append(...kids.flat(Infinity).filter((k) => k != null && k !== false));
  return el;
}
function s(tag, props = {}, text) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(props)) el.setAttribute(k, v);
  if (text != null) el.textContent = text;
  return el;
}

const day = (ms) => new Date(ms).toLocaleDateString('en-AU', { weekday: 'short', day: 'numeric', month: 'short' });
const time = (ms) => new Date(ms).toLocaleTimeString('en-AU', { hour: 'numeric', minute: '2-digit' });
const clock = (secs) => {
  const t = Math.floor(secs), m = Math.floor(t / 60) % 60, sec = String(t % 60).padStart(2, '0');
  return t >= 3600 ? `${Math.floor(t / 3600)}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
};
const long = (ms) => (ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms)} ms`);
const rate = (r) => (r >= 10 ? Math.round(r) : r.toFixed(1));
const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;

let data, last, page = 'flights', chosen = null, granted = false, drawing = 0;

const STATES = {
  waiting: ['', 'Waiting for Flight Simulator'],
  'in-menus': ['on', 'Flight Simulator is open. Waiting for you to fly.'],
  flying: ['on', 'Watching your flight'],
  blind: ['warn', "Flight Simulator is open, but its frames can't be timed"],
};

function drawStatus(status) {
  const [cls, text] = STATES[status.state];
  const count = status.state === 'flying' ? `. ${plural(status.stutters, 'stutter')} so far.` : '';
  $('status').className = cls;
  $('status').replaceChildren(h('i'), h('span', {}, status.problem && status.state !== 'waiting' ? status.problem : text + count));
}

function drawSetup() {
  const box = $('setup');
  box.className = data.allowed ? '' : 'tile';
  if (data.allowed) return box.replaceChildren();
  if (granted) return box.replaceChildren(h('p', {}, h('b', {}, 'Nearly there. '), 'Sign out of Windows and back in, and the watchdog can start timing frames.'));
  const said = h('span');
  const go = h('button.action', {
    onclick: async () => {
      go.disabled = true;
      try { await call('allow'); granted = true; drawSetup(); }
      catch (e) { said.textContent = ` ${e}`; go.disabled = false; }
    },
  }, 'Allow frame timing');
  box.replaceChildren(h('p', {}, h('b', {}, 'One step to set up. '), "Windows needs your permission before a program can time another program's frames. You'll only be asked once.", said), go);
}

// --- Flights ---------------------------------------------------------------------------------

async function drawFlights(main) {
  if (!data.flights.length) {
    main.replaceChildren(h('div.empty', {}, h('h1', {}, 'Go flying'), h('p.soft', {}, 'Leave this running in the tray and fly as usual. After you land, the flight shows up here with what made it stutter.')));
    return;
  }
  const id = data.flights.some((f) => f.id === chosen) ? chosen : data.flights[0].id;
  const mine = ++drawing;
  const d = await call('flight', { id });
  if (mine !== drawing || !d) return;
  const list = h('div.list', { role: 'group', 'aria-label': 'Flights' }, h('p.soft', {}, 'Stutters every 10 min'), data.flights.map((f) =>
    h('button', { 'aria-current': f.id === id && 'true', title: `${rate(f.rate)} stutters every 10 minutes`, onclick: () => { chosen = f.id; draw(); } },
      h('span', {}, f.aircraft || 'Flight'), h('b', {}, rate(f.rate)), h('small', {}, `${day(f.id)}, ${time(f.id)}`), h('small', {}, f.headline))));
  const scroll = main.querySelector('.list')?.scrollTop ?? 0;
  main.replaceChildren(list, detail(d));
  list.scrollTop = scroll;
  drawChart(d.flight);
}

function detail({ flight: f, verdict: v, rate: r }) {
  const fact = (value, label) => h('div.tile', {}, h('b', {}, value), h('span', {}, label));
  const parts = [
    h('section.tile.verdict', {},
      h('p.soft', {}, `${f.aircraft || 'Flight'}, ${day(f.id)} at ${time(f.id)}`),
      h('h1', {}, v.headline), h('p', {}, v.detail), h('p', {}, v.limit),
      v.next && h('p.next', {}, h('b', {}, 'Try next: '), v.next),
      !f.knew_flying && h('p.soft', {}, "The sim didn't say when you were flying, so time in menus may be counted.")),
    h('div.facts', {},
      fact(rate(r), 'Stutters every 10 minutes'), fact(Math.round(f.fps), 'Average frames a second'),
      fact(Math.round(f.low_fps), 'In the slowest 1%'), fact(f.vram_peak ? `${Math.round(f.vram_peak * 100)}%` : 'Unknown', 'Graphics memory at its fullest')),
  ];
  if (f.chart.length > 1) {
    const key = (cls, colour, text) => h('span', {}, h(cls, { style: `background:${colour}` }), text);
    parts.push(h('section.tile', {},
      h('div.head', {}, h('h2', {}, 'Time to draw each frame'),
        h('div.legend', {}, key('i.line', 'var(--white)', 'Usual'), key('i', 'var(--amber)', 'Stutter'), key('i', 'var(--red)', 'Half a second or more'))),
      s('svg', { id: 'chart', role: 'img', 'aria-label': `${v.detail} Every stutter is listed below.` })));
  }
  if (v.causes.length) {
    parts.push(h('section.tile', {}, h('div.head', {}, h('h2', {}, 'What caused the stutters'), h('span.soft', {}, 'Share of time lost')),
      v.causes.map((c) => h('div.cause', {}, h('span', {}, c.name),
        h('div', {}, h('div.bar', { style: `width:${Math.max(1, c.share * 100)}%` })), h('b', {}, `${Math.round(c.share * 100)}%`),
        h('small', {}, [plural(c.stutters, 'stutter'), c.who.join(', ')].filter(Boolean).join('. '))))));
  }
  if (f.stutters.length) {
    const worst = [...f.stutters].sort((a, b) => b.ms - a.ms).slice(0, 100).sort((a, b) => a.at - b.at);
    parts.push(h('details.tile', {}, h('summary', {}, f.stutters.length > 100 ? 'The 100 longest stutters' : 'Every stutter'),
      h('table', {}, h('thead', {}, h('tr', {}, ['Into the flight', 'Length', 'What was going on'].map((t) => h('th', { scope: 'col' }, t)))),
        h('tbody', {}, worst.map((x) => h('tr', {}, h('td', {}, clock(x.at)), h('td', {}, long(x.ms)), h('td', {}, x.reasons.map((y) => y.evidence).join(' '))))))));
  }
  return h('div.detail', {}, parts);
}

// Frames take 15 to 50 ms and freezes can take seconds, so the scale is logarithmic: each step up
// is about three times longer.
function drawChart(f) {
  const svg = $('chart');
  if (!svg) return;
  const W = svg.clientWidth, H = svg.clientHeight, L = 52, B = 22, T = 8, R = 8;
  const end = Math.max(f.chart.at(-1)[0], f.stutters.at(-1)?.at ?? 0, 1);
  const top = Math.max(300, ...f.stutters.map((x) => x.ms)) * 1.2;
  const x = (at) => L + (at / end) * (W - L - R);
  const y = (ms) => T + (1 - Math.log(Math.min(Math.max(ms, 5), top) / 5) / Math.log(top / 5)) * (H - T - B);
  svg.replaceChildren();
  for (const ms of [10, 30, 100, 300, 1000, 3000].filter((v) => v < top)) {
    svg.append(s('line', { x1: L, x2: W - R, y1: y(ms), y2: y(ms), stroke: 'var(--track)' }), s('text', { x: L - 8, y: y(ms) + 4, 'text-anchor': 'end' }, long(ms).replace('.0', '')));
  }
  const step = [60, 300, 600, 1200, 1800, 3600, 7200].find((v) => end / v <= 8) ?? 14400;
  for (let t = 0; t <= end; t += step) svg.append(s('text', { x: x(t), y: H - 4, 'text-anchor': t ? 'middle' : 'start' }, t ? `${t / 60} min` : '0'));
  // A gap in the readings is time in a menu, so the line breaks there.
  const usual = f.chart.map((p, i) => p[0] - (f.chart[i - 1]?.[0] ?? p[0])).sort((a, b) => a - b)[Math.floor(f.chart.length / 2)];
  const path = f.chart.map((p, i) => `${i && p[0] - f.chart[i - 1][0] <= usual * 4 + 5 ? 'L' : 'M'}${x(p[0]).toFixed(1)} ${y(p[1]).toFixed(1)}`).join('');
  svg.append(s('path', { d: path, fill: 'none', stroke: 'var(--white)', 'stroke-width': 2, 'stroke-linejoin': 'round' }));
  for (const m of f.stutters) svg.append(s('circle', { cx: x(m.at), cy: y(m.ms), r: 4.5, fill: m.ms >= 500 ? 'var(--red)' : 'var(--amber)', stroke: 'var(--bottom)', 'stroke-width': 2 }));
  const ring = s('circle', { r: 7, fill: 'none', stroke: 'var(--white)', 'stroke-width': 2, visibility: 'hidden' });
  svg.append(ring);

  const tip = $('tip');
  svg.onpointerleave = () => { tip.hidden = true; ring.setAttribute('visibility', 'hidden'); };
  svg.onpointermove = (e) => {
    const box = svg.getBoundingClientRect(), px = e.clientX - box.left, py = e.clientY - box.top;
    let near = null, far = 24;
    for (const m of f.stutters) {
      const d = Math.hypot(x(m.at) - px, y(m.ms) - py);
      if (d < far) [near, far] = [m, d];
    }
    if (!near) return svg.onpointerleave();
    ring.setAttribute('cx', x(near.at)); ring.setAttribute('cy', y(near.ms)); ring.setAttribute('visibility', 'visible');
    tip.replaceChildren(h('b', {}, `${long(near.ms)}, ${clock(near.at)} into the flight`), ...near.reasons.map((r) => h('div', {}, r.evidence)));
    tip.hidden = false;
    tip.style.left = `${Math.min(e.clientX + 14, innerWidth - tip.offsetWidth - 10)}px`;
    tip.style.top = `${Math.max(10, e.clientY - tip.offsetHeight - 14)}px`;
  };
}

// --- Changes ---------------------------------------------------------------------------------

const GROUPS = {
  msfs: 'Flight Simulator settings', addons: 'Add-ons in the Community folder', windows: 'Windows', graphics: 'Graphics driver',
  amd: 'AMD Adrenalin', nvidia: 'NVIDIA', hardware: 'PC and BIOS', startup: 'Starts with Windows', programs: 'Installed programs',
};

function show(change, value) {
  if (value == null) return 'none';
  if (change.name.endsWith('level of detail') && !isNaN(value)) return String(Math.round(value * 100)); // as the sim shows it
  if (/enabled$/.test(change.name)) return { 0: 'Off', 1: 'On' }[value] ?? value;
  return value || 'blank';
}

function changeList(changes, most = 8) {
  const out = [];
  for (const [group, name] of Object.entries(GROUPS)) {
    const mine = changes.filter((c) => c.group === group);
    if (!mine.length) continue;
    out.push(h('p.group', {}, name));
    const rows = mine.map((c) => h('div.change', {}, h('span', {}, c.name),
      group === 'nvidia' ? h('span', {}, 'Changed') : c.from == null ? h('span', {}, 'Added ', h('em', {}, show(c, c.to))) : c.to == null ? h('span', {}, `Removed (was ${show(c, c.from)})`) : h('span', {}, `${show(c, c.from)} to `, h('em', {}, show(c, c.to))),
      h('button.small', { title: 'Stop listing this setting', 'aria-label': `Ignore ${c.name}`, onclick: () => call('ignore', { group: c.group, key: c.key }) }, 'Ignore')));
    out.push(...rows.slice(0, most));
    if (rows.length > most) out.push(h('details', {}, h('summary', {}, `${rows.length - most} more`), rows.slice(most)));
  }
  return out;
}

function effect(b) {
  if (b.effect === 'routine') return ['', 'Programs updating themselves. Not compared.'];
  const from = rate(b.before.rate), to = rate(b.after.rate);
  switch (b.effect) {
    case 'better': return ['Better', `${from} down to ${to} stutters every 10 minutes`];
    case 'worse': return ['Worse', `${from} up to ${to} stutters every 10 minutes`];
    case 'same': return ['No clear difference', `${from} before, ${to} after, every 10 minutes`];
    default: return ['Too soon to tell', b.before.minutes < 20 ? 'Not enough flying before this change to compare' : `${Math.ceil(20 - b.after.minutes)} more minutes of flying needed`];
  }
}

function drawChanges(main) {
  const said = h('p.soft', { role: 'status' });
  const input = h('input', { placeholder: "Anything it can't see, such as “turned on EXPO in the BIOS”", 'aria-label': 'Note about a change', maxlength: 300 });
  const form = h('form.note', {
    onsubmit: async (e) => {
      e.preventDefault();
      try { await call('note', { text: input.value }); input.value = ''; } catch (err) { said.textContent = err; }
    },
  }, input, h('button.action', {}, 'Add note'));
  const best = data.best;
  main.replaceChildren(
    h('section.tile', {}, h('div.head', {}, h('h2', {}, 'Note a change yourself')), form, said),
    ...(best ? [h('section.tile', {}, h('div.head', {}, h('h2', {}, `Your smoothest flight was ${day(best.id)}`), h('span.soft', {}, `${rate(best.rate)} stutters every 10 minutes`)),
      best.changes.length ? h('details', {}, h('summary', {}, `${plural(best.changes.length, 'thing')} changed since`), changeList(best.changes, 50)) : h('p.soft', {}, 'Nothing has changed since then.'))] : []),
    ...data.batches.map((b) => {
      const [word, why] = effect(b), count = b.changes.filter((c) => !(c.group === 'programs' && c.from != null && c.to != null)).length + b.notes.length;
      const called = b.effect === 'better' || b.effect === 'worse';
      return h('section.tile', {},
        h('div.head', {}, h('h2', {}, `${day(b.at)}, ${time(b.at)}`), word && h(`span.effect.${b.effect}`, {}, h('i'), word)),
        h('p', {}, why, b.aircraft && b.effect !== 'too-soon' && `, comparing your ${b.aircraft} flights only`),
        called && count > 1 && h('p.soft', {}, `${count} things changed at once, so any of them could be the reason.`),
        called && b.other_aircraft && h('p.soft', {}, 'You flew different aircraft before and after, which may be the real reason.'),
        b.notes.length > 0 && [h('p.group', {}, 'Your notes'), b.notes.map((n) => h('div.wrote', {}, h('span', {}, n.text), h('button.small', { 'aria-label': `Delete note: ${n.text}`, onclick: () => call('delete_note', { at: n.at }) }, 'Delete')))],
        b.effect === 'routine' ? h('details', {}, h('summary', {}, plural(b.changes.length, 'update')), changeList(b.changes)) : changeList(b.changes));
    }),
    ...(data.batches.length ? [] : [h('div.empty', {}, h('h1', {}, 'Nothing has changed yet'), h('p.soft', {}, 'Settings, drivers, add-ons and Windows updates show up here by themselves. After a few flights, each one says whether it helped.'))]));
}

// --- Settings --------------------------------------------------------------------------------

function drawSettings(main) {
  const auto = h('input', { type: 'checkbox', id: 'auto', checked: data.autostart, onchange: () => call('autostart', { on: auto.checked }).catch(() => { auto.checked = !auto.checked; }) });
  main.replaceChildren(h('section.tile', {},
    h('div.setting', {}, h('label', { for: 'auto' }, h('b', {}, 'Start with Windows'), h('p.soft', {}, 'It waits in the tray and only starts measuring when the sim opens.')), auto),
    h('div.setting', {}, h('div', {}, h('b', {}, 'Your history'), h('p.soft', {}, 'Flights and changes are kept in a folder on this PC and never sent anywhere.')), h('button.action.plain', { onclick: () => call('open_folder') }, 'Open folder')),
    data.ignored > 0 && h('div.setting', {}, h('div', {}, h('b', {}, `${plural(data.ignored, 'setting')} ignored`), h('p.soft', {}, "They're still recorded, just not listed.")), h('button.action.plain', { onclick: () => call('ignore_nothing') }, 'List them again')),
    h('div.setting', {}, h('p.soft', {}, `Stutter Watchdog ${data.version}. It only reads settings, and never changes them. Frame timing by PresentMon from Intel.`))));
}

// ---------------------------------------------------------------------------------------------

async function draw() {
  const main = $('page');
  main.className = page;
  for (const b of document.querySelectorAll('nav button')) b.dataset.page === page ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current');
  drawStatus(data.status);
  drawSetup();
  if (page === 'flights') await drawFlights(main);
  else if (page === 'changes') drawChanges(main);
  else drawSettings(main);
}

async function refresh() {
  // Don't pull the page out from under someone typing a note.
  if (document.activeElement?.matches('.note input') && document.activeElement.value) return;
  const now = await call('overview'), mine = JSON.stringify(now);
  granted ||= await call('granted');
  data = now;
  // Nothing new: leave the page alone, so what's open stays open.
  if (mine === last) return;
  last = mine;
  await draw();
}

for (const b of document.querySelectorAll('nav button')) b.onclick = () => { page = b.dataset.page; draw(); };
let resizing;
addEventListener('resize', () => { clearTimeout(resizing); resizing = setTimeout(() => page === 'flights' && data && draw(), 150); });
window.__TAURI__.event.listen('changed', refresh);
setInterval(async () => { if (!document.hidden && data) drawStatus(await call('status')); }, 2000);
refresh();
