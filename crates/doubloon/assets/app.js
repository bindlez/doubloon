'use strict';

/* Doubloon's dashboard. No framework, no bundler: the server ships these three
   files from the binary and the browser does the rest. */

const TOKEN = location.pathname.split('/')[2] || '';
const api = (p) => `/s/${TOKEN}${p}`;

const TABS = ['collection', 'passes', 'scan', 'odds', 'session', 'insights', 'setup'];
// Tabs whose controls (or scan result) hold state: the poll must not re-render
// them. Scan is here because re-rendering reloads its capture image.
const INTERACTIVE_TABS = new Set(['odds', 'setup', 'passes', 'scan']);

let state = null;
let tab = (() => {
  // A link to #passes or #scan is the user asking for that tab; otherwise the
  // last tab they were on.
  const hash = location.hash.replace('#', '');
  if (TABS.includes(hash)) return hash;
  try {
    const saved = localStorage.getItem('doubloon.tab');
    if (TABS.includes(saved)) return saved;
  } catch (e) { /* private mode */ }
  return 'collection';
})();
let pendingRoi = null;
let setupDirty = false;
let oddsInputs = null;
let scanResult = null;
let scanAt = 0;
let scanBusy = false;
const collapsedTiers = new Set();
let collapsedReady = false;

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

const esc = (s) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
  }[c]));

const fmt = (n, d = 0) => {
  if (n === null || n === undefined || !isFinite(n)) return '—';
  return Number(n).toLocaleString('en-US', { maximumFractionDigits: d, minimumFractionDigits: d });
};

const pct = (x) => {
  if (x === null || x === undefined || !isFinite(x)) return '—';
  if (x <= 0) return '0%';
  if (x < 0.0001) return '<0.01%';
  if (x < 0.01) return (x * 100).toFixed(4) + '%';
  return (x * 100).toFixed(2) + '%';
};

const oneIn = (x) => (x && isFinite(x) ? '1 in ' + fmt(x) : '—');

function hours(h) {
  if (h === null || h === undefined || !isFinite(h)) return '—';
  if (h >= 72) return fmt(h / 24, 0) + ' days';
  if (h >= 2) return fmt(h, 0) + ' h';
  return fmt(h * 60, 0) + ' min';
}

function countdown(sec) {
  if (sec === null || sec === undefined) return '—';
  if (sec <= 0) return 'closed';
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function ago(unix) {
  if (!unix) return 'never';
  const s = Math.max(0, Math.floor(Date.now() / 1000) - unix);
  if (s < 60) return s + 's ago';
  if (s < 3600) return Math.floor(s / 60) + 'm ago';
  return Math.floor(s / 3600) + 'h ago';
}

let toastTimer = null;
function toast(msg, bad = false) {
  const el = $('#toast');
  el.textContent = msg;
  el.hidden = false;
  el.style.borderColor = bad ? '#7a3030' : '';
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.hidden = true; }, 3200);
}

async function getState() {
  const r = await fetch(api('/api/state'), { cache: 'no-store' });
  if (!r.ok) throw new Error('HTTP ' + r.status);
  return r.json();
}

async function post(path, body) {
  const r = await fetch(api(path), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body ?? {}),
  });
  const data = await r.json();
  if (data && data.ok === false) throw new Error(data.error || 'request failed');
  return data;
}

/* ------------------------------------------------------------------ header */

function renderHeader() {
  const s = state.season;
  $('#season').innerHTML =
    `<b>${esc(s.label)}</b> · ends ${esc(s.end_label)} · ` +
    `<b id="left">${countdown(s.seconds_left)}</b> left`;
  const st = $('#status');
  st.className = 'status ' + state.live.status;
  st.innerHTML = `<span class="dot"></span>${esc(state.live.status)}`;
}

/* -------------------------------------------------------------- collection */

function renderCollection() {
  const set = state.set;
  const made = set.owned / set.total;
  const firstRun = !state.totals.chests && !set.owned && state.live.status === 'idle';

  let html = (firstRun
    ? `<div class="card welcome">
        <h2>First chest</h2>
        <p class="note">Three steps and the numbers start: <b>1</b> grab a frame in Setup,
        <b>2</b> drag a box around the <b>+XP CHEST</b> pop-up, <b>3</b> play. The overlay stays
        one number; everything else is here for after the match.</p>
        <div class="row-actions">
          <button class="action" data-goto="setup">Open Setup</button>
          <button class="action ghost" data-goto="scan">Try the screen reader</button>
        </div>
      </div>`
    : '') + `
    <div class="hero">
      <div class="big">${set.owned}<small> / ${set.total}</small></div>
      <div class="meta">treasures collected<br><b>${set.total - set.owned}</b> still out there</div>
      <div class="meta" style="margin-left:auto;text-align:right">
        ${esc(state.odds.window)}<br>
        <span class="note">token ${oneIn(state.odds.token_one_in)}</span>
      </div>
    </div>
    <div class="bar" title="${set.owned} of ${set.total}">
      <div class="fill" style="width:${(made * 100).toFixed(2)}%"></div>
      <div class="ticks"></div>
    </div>
    <p class="note" style="margin-bottom:18px">
      Each unique item keeps its own fixed rate and cannot repeat. A closed tier is
      done: owning its items does not move the odds on anything else.
    </p>`;

  // Closed tiers start collapsed; the user's own collapse/expand survives the
  // two-second refresh, which a <details> element would not.
  if (!collapsedReady) {
    for (const t of set.tiers) if (t.closed) collapsedTiers.add(t.key);
    collapsedReady = true;
  }

  for (const tier of set.tiers) {
    const items = set.items.filter((i) => i.category === tier.key);
    const shut = collapsedTiers.has(tier.key);
    html += `
      <div class="tier ${tier.closed ? 'closed' : ''}" data-tier="${tier.key}">
        <div class="tier-head" data-tier="${tier.key}" role="button" tabindex="0">
          <span class="name">${esc(tier.label)}</span>
          <span class="count">${tier.owned}/${tier.total}</span>
          <span class="badge ${tier.reach_key}">${esc(tier.reach)}</span>
          <span class="spacer"></span>
          <span class="count">${oneIn(tier.one_in)} each</span>
        </div>
        <div class="items" ${shut ? 'hidden' : ''}>
          ${items.map(itemRow).join('')}
        </div>
      </div>`;
  }

  html += `
    <div class="lane-b">
      <div class="k">Lane B · the lottery</div>
      <div class="row">
        <div class="title">Pirate Shop Access</div>
        <div class="odds">1 in 137,500 per chest · item shop free for 14 days</div>
        <div class="chance">${state.odds.owned ? 'owned' : pct(state.odds.chance)}</div>
      </div>
      <div class="why">
        ${state.odds.owned
          ? 'You have it. Lane B is closed: there is nothing left to chase on this side.'
          : 'Chance of at least one so far, using the multiplier that was live for each chest.'}
        ${state.odds.owned ? '' : 'There is no bar here on purpose: chests are independent trials, so a bar would be a lie with a progress animation.'}
      </div>
      <div style="margin-top:10px">
        <button class="action ghost" data-token="${state.odds.owned ? '0' : '1'}">
          ${state.odds.owned ? 'Clear the token record' : 'I actually got the token'}
        </button>
      </div>
    </div>`;

  if (set.banner) {
    html += `
      <div class="banner">
        <div class="t">${esc(set.banner.title)}</div>
        <div class="b">${esc(set.banner.body)}</div>
      </div>`;
  }

  return html;
}

function itemRow(item) {
  return `
    <div class="item ${item.owned ? 'owned' : ''}">
      <button class="check" data-item="${esc(item.id)}" data-owned="${item.owned ? '1' : '0'}"
              aria-label="${item.owned ? 'mark as missing' : 'mark as collected'}">✓</button>
      <span class="label">${esc(item.name)}</span>
      ${item.note ? `<span class="note">${esc(item.note)}</span>` : ''}
      <span class="rate">${oneIn(item.one_in)}${item.week ? ` · W${item.week}` : ''}</span>
    </div>`;
}

function bindCollection() {
  // `onclick`, not `addEventListener`: the section element survives every
  // re-render, so listeners would stack up and one click would toggle N times.
  $('#collection').onclick = async (e) => {
    const head = e.target.closest('.tier-head');
    if (head) {
      const key = head.dataset.tier;
      if (collapsedTiers.has(key)) collapsedTiers.delete(key);
      else collapsedTiers.add(key);
      renderActive(true);
      return;
    }
    const tok = e.target.closest('[data-token]');
    if (tok) {
      tok.disabled = true;
      try {
        state = await post('/api/find', { item_id: 'token-pirate-shop-access', owned: tok.dataset.token === '1' });
        renderHeader();
        renderActive(true);
      } catch (err) {
        toast(err.message, true);
        tok.disabled = false;
      }
      return;
    }
    const btn = e.target.closest('.check');
    if (!btn) return;
    const owned = btn.dataset.owned === '1';
    btn.disabled = true;
    try {
      state = await post('/api/find', { item_id: btn.dataset.item, owned: !owned });
      renderHeader();
      renderActive(true);
    } catch (err) {
      toast(err.message, true);
      btn.disabled = false;
    }
  };
  const section = $('#collection');
  section.onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    const head = e.target.closest('.tier-head');
    if (!head) return;
    e.preventDefault();
    head.click();
  };
}

/* -------------------------------------------------------------------- odds */

/* ----------------------------------------------------------------- passes */

function renderPasses() {
  const passes = state.passes || [];
  const left = countdown(state.season.seconds_left);
  const plural = (n, noun) => `${fmt(n)} ${noun}${n === 1 ? '' : 's'}`;

  const cards = passes
    .map((p) => {
      const frac = p.target ? Math.min(1, p.level / p.target) : 0;
      const percent = Math.round(frac * 100);
      const past = p.level - p.target;
      const standing =
        past > 0
          ? `${plural(past, p.noun)} past the end`
          : past === 0
            ? 'track complete'
            : `${plural(p.left, p.noun)} to go`;
      return `
        <div class="card pass">
          <h2>${esc(p.label)}</h2>
          <div class="pass-level"><span class="n">${fmt(p.level)}</span><span class="of">/ ${fmt(p.target)}</span></div>
          <div class="bar" title="${percent}%"><div class="fill" style="width:${(frac * 100).toFixed(1)}%"></div></div>
          <div class="pass-meta">
            <span>${standing}</span>
            <b>${percent}%</b>
          </div>
          <div class="pass-controls">
            <button class="action ghost" data-pass="${esc(p.id)}" data-delta="-1" aria-label="one ${esc(p.noun)} less">−</button>
            <input class="pass-input" type="number" inputmode="numeric" min="0" max="${p.target}"
                   value="${p.level}" data-pass-level="${esc(p.id)}" aria-label="${esc(p.label)} ${esc(p.noun)}">
            <button class="action" data-pass="${esc(p.id)}" data-delta="1" aria-label="one ${esc(p.noun)} more">+1</button>
          </div>
          <label class="pass-target">track length
            <input type="number" inputmode="numeric" min="1" max="500" value="${p.target}"
                   data-pass-target="${esc(p.id)}" aria-label="${esc(p.label)} track length">
            <span class="hint">${p.target === p.default_target ? 'default' : 'custom'}</span>
          </label>
          <p class="note">${esc(p.note)} · ${esc(p.xp_note)}</p>
        </div>`;
    })
    .join('');

  return `
    <div class="pass-head">
      <p class="note pass-season">Season ends in <b>${left}</b>. A pass can close earlier than the season —
      the pass screen in game is the authority.</p>
      <button class="action ghost" data-goto="scan">Read from screen</button>
    </div>
    <div class="pass-grid">${cards}</div>
    <div class="card">
      <h2>One XP pool, three tracks</h2>
      <p class="note">Fortnite levels every pass from the same Season XP, so a match moves all three at once.
      Track lengths change between seasons: set each one to what your pass screen shows, or press
      <b>Read from screen</b> and let the scanner pair the numbers it finds. Either way the level is
      checked by you before it is saved.</p>
    </div>`;
}

let passSeq = 0;

async function changePass(id, body) {
  const seq = ++passSeq;
  try {
    const next = await post('/api/pass', { id, ...body });
    // Two fast clicks are two requests; only the newest answer may be drawn.
    if (seq !== passSeq) return;
    state = next;
    renderHeader();
    renderActive(true);
    const p = (state.passes || []).find((x) => x.id === id);
    if (p) toast(`${p.label}: ${p.noun} ${fmt(p.level)} / ${fmt(p.target)}`);
  } catch (e) {
    toast(e.message, true);
  }
}

function bindPasses() {
  const root = $('#passes');
  // The section outlives its content, so assign the handlers instead of adding
  // them: a stacked listener would count one click twice (or four times after
  // the next render).
  root.onclick = (e) => {
    const b = e.target.closest('[data-pass]');
    if (!b) return;
    changePass(b.dataset.pass, { delta: Number(b.dataset.delta) });
  };
  const readNum = (el) => {
    const raw = el.value.trim();
    if (!raw) return null;
    const n = Number(raw);
    return Number.isFinite(n) ? Math.round(n) : null;
  };
  root.onchange = (e) => {
    const level = e.target.closest('[data-pass-level]');
    if (level) {
      const value = readNum(level);
      // An emptied field is not a level of zero. Put the stored value back.
      if (value === null) return renderActive(true);
      changePass(level.dataset.passLevel, { level: value });
      return;
    }
    const target = e.target.closest('[data-pass-target]');
    if (target) {
      const value = readNum(target);
      if (value === null || value < 1) {
        toast('Track length must be at least 1', true);
        return renderActive(true);
      }
      changePass(target.dataset.passTarget, { target: value });
    }
  };
}

/* -------------------------------------------------------------------- scan */

function renderScan() {
  const r = scanResult;
  const lines = (r && r.lines) || [];
  const passes = (r && r.passes) || [];

  const boxes = r
    ? lines
        .map((l) => {
          const left = ((l.x / r.frame.w) * 100).toFixed(2);
          const top = ((l.y / r.frame.h) * 100).toFixed(2);
          const w = ((l.w / r.frame.w) * 100).toFixed(2);
          const h = ((l.h / r.frame.h) * 100).toFixed(2);
          return `<span class="scan-box" style="left:${left}%;top:${top}%;width:${w}%;height:${h}%" title="${esc(l.text)}"></span>`;
        })
        .join('')
    : '';

  const hits = passes
    .map((p) => {
      const usable = p.id && (p.level !== null || p.target !== null);
      const values = `${p.level !== null ? fmt(p.level) : '?'}${p.target !== null ? ' / ' + fmt(p.target) : ''}`;
      return `<div class="scan-hit">
        <div class="scan-hit-main">
          <b>${esc(p.label)}</b>
          <span class="scan-values">${values}</span>
          <span class="note">from “${esc(p.evidence)}”</span>
        </div>
        ${usable
          ? `<button class="action" data-use-pass="${esc(p.id)}" data-level="${p.level ?? ''}" data-target="${p.target ?? ''}">Use</button>`
          : `<span class="note">no pass id on this screen</span>`}
      </div>`;
    })
    .join('');

  const status = r
    ? `${fmt(r.ms)} ms · ${esc(r.source)} · ${fmt(r.frame.w)}×${fmt(r.frame.h)} · ${esc(r.language)}${r.note ? ' · ' + esc(r.note) : ''}`
    : '';

  return `
    <div class="card">
      <h2>Read the screen</h2>
      <p class="note" style="margin-bottom:12px">
        Open your pass screen in Fortnite, then press Read screen. Doubloon asks the game
        window for its own surface, so having this dashboard in front does not matter. It
        shows every line it recognized and the numbers it could make sense of — nothing is
        saved until you press <b>Use</b>.
      </p>
      <div class="row-actions">
        <button class="action" id="scan-go" ${scanBusy ? 'disabled' : ''}>${scanBusy ? 'Reading…' : 'Read screen'}</button>
        <button class="action ghost" id="scan-copy" ${r && r.text ? '' : 'disabled'}>Copy text</button>
        <span class="scan-status">${status}</span>
      </div>
      ${r ? '' : '<div class="scan-empty">Nothing read yet. The first scan shows the captured frame with a box around every line it recognized.</div>'}
    </div>

    ${passes.length
      ? `<div class="card">
          <h2>Pass readings</h2>
          <div class="scan-hits">${hits}</div>
          <p class="note">A reading is only a suggestion: the pass screen in game stays the authority,
          and a level above a shortened track is kept rather than clamped.</p>
        </div>`
      : ''}

    ${r
      ? `<div class="card">
          <h2>What it saw</h2>
          ${passes.length
            ? ''
            : '<p class="note" style="margin-bottom:12px">No pass numbers in this frame. Open the pass screen and read again — every box below is a line the OCR engine recognized.</p>'}
          <div class="stage scan-stage">
            <img id="scan-img" src="${api('/api/scan/frame?ts=' + scanAt)}" alt="The frame the scanner read">
            ${boxes}
          </div>
          <details class="scan-raw" ${passes.length ? '' : 'open'} style="margin-top:14px">
            <summary>${fmt(lines.length)} line${lines.length === 1 ? '' : 's'} recognized</summary>
            <pre class="scan-text">${esc(r.text || '(no text)')}</pre>
          </details>
        </div>`
      : ''}`;
}

function bindScan() {
  const root = $('#scan');
  root.onclick = async (e) => {
    if (e.target.closest('#scan-go')) {
      await doScan();
      return;
    }
    if (e.target.closest('#scan-copy')) {
      if (!scanResult) return;
      try {
        await navigator.clipboard.writeText(scanResult.text || '');
        toast('Recognized text copied.');
      } catch (err) {
        toast('The clipboard is blocked in this browser.', true);
      }
      return;
    }
    const use = e.target.closest('[data-use-pass]');
    if (!use) return;
    const body = {};
    if (use.dataset.level !== '') body.level = Number(use.dataset.level);
    if (use.dataset.target !== '') body.target = Number(use.dataset.target);
    if (!('level' in body) && !('target' in body)) return;
    use.disabled = true;
    await changePass(use.dataset.usePass, body);
    use.disabled = false;
  };
}

async function doScan() {
  if (scanBusy) return;
  scanBusy = true;
  renderActive(true);
  try {
    const r = await post('/api/scan', {});
    scanResult = r;
    scanAt = Date.now();
    const hits = (r.passes || []).length;
    toast(`Read ${r.lines.length} lines${hits ? ` · ${hits} pass reading${hits === 1 ? '' : 's'}` : ''}`);
  } catch (e) {
    toast(e.message, true);
  } finally {
    scanBusy = false;
    renderActive(true);
  }
}

function renderOdds() {
  if (!oddsInputs) {
    // "The next N chests" should start at a session, not at the whole history:
    // defaulting to the ledger total made the projection duplicate the chance
    // already shown in Lane B.
    oddsInputs = {
      chests: 100,
      mult: String(state.odds.multiplier),
      rate: Math.round(state.rate.per_hour || 0) || 45,
    };
  }
  const options = [
    ['1', 'Normal rates'],
    ['1.5', 'Treasure Hours 1.5×'],
    ['2', 'Treasure Hours 2×'],
  ];
  if (!options.some(([v]) => v === oddsInputs.mult)) {
    options.push([oddsInputs.mult, oddsInputs.mult + '× (live)']);
  }

  return `
    <div class="card">
      <h2>What the next N chests are worth</h2>
      <div class="grid g3">
        <label class="field"><span>chests to project</span>
          <input id="o-chests" type="number" min="0" step="1" value="${oddsInputs.chests}"></label>
        <label class="field"><span>multiplier</span>
          <select id="o-mult">
            ${options.map(([v, l]) => `<option value="${v}" ${v === oddsInputs.mult ? 'selected' : ''}>${esc(l)}</option>`).join('')}
          </select></label>
        <label class="field"><span>your rate (chests / hour)</span>
          <input id="o-rate" type="number" min="1" step="1" value="${oddsInputs.rate}"></label>
      </div>
      <p class="note">
        Base rate ${oneIn(state.odds.token_one_in)} per chest. Today: ${esc(state.odds.window)}
        ${state.odds.confirmed ? '' : '· <b style="color:var(--amber)">rate unconfirmed</b>'}.
      </p>
    </div>
    <div id="odds-out"></div>`;
}

function bindOdds() {
  for (const id of ['o-chests', 'o-mult', 'o-rate']) {
    const el = document.getElementById(id);
    if (el) el.addEventListener('input', () => {
      oddsInputs = {
        chests: Math.max(0, Number($('#o-chests').value) || 0),
        mult: $('#o-mult').value,
        rate: Math.max(1, Number($('#o-rate').value) || 1),
      };
      updateOdds();
    });
  }
}

function updateOdds() {
  const out = $('#odds-out');
  if (!out || !oddsInputs) return;
  const p = state.odds.token_rate;
  const m = Math.max(0.0001, Number(oddsInputs.mult) || 1);
  const pe = Math.min(0.999999, p * m);
  const n = Math.max(0, oddsInputs.chests);
  const chance = 1 - Math.pow(1 - pe, n);
  const rate = Math.max(1, oddsInputs.rate);

  const nFor = (c) => Math.max(1, Math.ceil(Math.log(1 - c) / Math.log(1 - pe)));
  const n50 = nFor(0.5);
  const n90 = nFor(0.9);
  const ladder = [0.1, 0.25, 0.5, 0.9].map((c) => ({ c, n: nFor(c) }));

  const xmax = Math.max(n90, n) * 1.05;
  const W = 720, H = 230, pad = 34;
  const X = (v) => pad + (v / xmax) * (W - pad * 2);
  const Y = (v) => H - pad - v * (H - pad * 2);
  const pts = [];
  for (let i = 0; i <= 120; i++) {
    const v = (xmax * i) / 120;
    pts.push([X(v), Y(1 - Math.pow(1 - pe, v))]);
  }
  const path = pts.map((pt, i) => `${i ? 'L' : 'M'}${pt[0].toFixed(1)} ${pt[1].toFixed(1)}`).join(' ');
  const mx = X(Math.min(n, xmax));
  const my = Y(chance);

  out.innerHTML = `
    <div class="card">
      <div class="stats">
        <div class="stat"><div class="k">chance at least one</div>
          <div class="v">${pct(chance)}</div><div class="n">after ${fmt(n)} chests</div></div>
        <div class="stat"><div class="k">that is</div>
          <div class="v">${chance > 0 ? oneIn(1 / chance) : '—'}</div><div class="n">on average</div></div>
        <div class="stat"><div class="k">chests to 50%</div>
          <div class="v">${fmt(n50)}</div><div class="n">${hours(n50 / rate)} at ${fmt(rate)}/h</div></div>
        <div class="stat"><div class="k">chests to 90%</div>
          <div class="v">${fmt(n90)}</div><div class="n">${hours(n90 / rate)} at ${fmt(rate)}/h</div></div>
      </div>
    </div>

    <div class="card">
      <h2>The curve is exponential, not a progress bar</h2>
      <svg class="curve" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img"
           aria-label="Chance of at least one token against chests opened">
        <line class="axis" x1="${pad}" y1="${H - pad}" x2="${W - pad}" y2="${H - pad}"></line>
        <line class="axis" x1="${pad}" y1="${pad}" x2="${pad}" y2="${H - pad}"></line>
        <line class="marker" x1="${mx}" y1="${pad}" x2="${mx}" y2="${H - pad}"></line>
        <circle class="dot" cx="${mx}" cy="${my}" r="4"></circle>
        <path class="line" d="${path}"></path>
        <text x="${pad}" y="${H - 12}">0</text>
        <text x="${W / 2}" y="${H - 12}" text-anchor="middle">${fmt(Math.round(xmax / 2))} chests</text>
        <text x="${W - pad}" y="${H - 12}" text-anchor="end">${fmt(Math.round(xmax))}</text>
        <text x="${pad - 6}" y="${Y(0.5)}" text-anchor="end">50%</text>
        <text x="${pad - 6}" y="${Y(0.9)}" text-anchor="end">90%</text>
        <text x="${Math.min(mx + 8, W - pad - 96)}" y="${pad + 32}">at ${fmt(Math.round(Math.min(n, xmax)))} chests</text>
      </svg>
      <p class="note">
        Doubling the chests does not double the chance — it doubles the exponent.
        That is why every step toward the token costs more than the last. The dot
        is where your ledger sits on that curve: a probability, not a position.
      </p>
    </div>

    <div class="card">
      <h2>Ladder</h2>
      <table>
        <tr><th>confidence</th><th class="num">chests</th><th class="num">hours at ${fmt(rate)}/h</th></tr>
        ${ladder.map((r) => `
          <tr><td>${Math.round(r.c * 100)}%</td>
              <td class="num">${fmt(r.n)}</td>
              <td class="num">${hours(r.n / rate)}</td></tr>`).join('')}
      </table>
    </div>

    <div class="card">
      <h2>The rest of the pool is the reason to play</h2>
      <p class="note" style="margin-bottom:12px">
        You sample the treasure pool about every
        <b style="color:var(--text)">${fmt(state.odds.any_treasure_one_in_normal, 0)}</b> chests
        normally and every <b style="color:var(--text)">${fmt(state.odds.any_treasure_one_in_golden, 0)}</b>
        during Golden Week. The token is one hit in about 2,200 treasure hits: the other
        30 outcomes are what a session actually returns.
      </p>
      <table>
        <tr><th>target</th><th class="num">per chest</th><th class="num">chests to 50%</th></tr>
        ${[
          ['One loading screen', 272],
          ['One jam track', 391],
          ['One pickaxe / back bling', 568],
          ['Any gizmo (consumable)', 127],
          ['One vehicle & decal', 7813],
          ['Pirate Shop Access', 137500],
          ['One gold outfit', 1562500],
        ].map(([label, rateOne]) => {
          const pr = 1 / rateOne;
          return `<tr><td>${label}</td>
            <td class="num">1 in ${fmt(rateOne)}</td>
            <td class="num">${fmt(Math.ceil(Math.log(0.5) / Math.log(1 - pr)))}</td></tr>`;
        }).join('')}
      </table>
      <p class="note" style="margin-top:10px">
        The last row is 11× rarer than the token, not "the other big prize".
        No multiplier this season brought it into reach.
      </p>
    </div>`;
}

/* ----------------------------------------------------------------- session */

function renderSession() {
  const t = state.totals;
  const s = state.session;
  const live = state.live;
  const n50 = state.odds.chests_to_50;

  const sessions = state.sessions || [];
  const sessionRows = sessions.length
    ? `<table>
        <tr><th>started</th><th class="num">chests</th><th class="num">minutes</th><th class="num">per hour</th></tr>
        ${sessions
          .map((x) => {
            const when = new Date(x.first * 1000).toLocaleString([], {
              month: 'short',
              day: 'numeric',
              hour: '2-digit',
              minute: '2-digit',
            });
            return `<tr>
              <td>${esc(when)}</td>
              <td class="num">${fmt(x.chests)}</td>
              <td class="num">${x.minutes ? fmt(x.minutes) + 'm' : '<1m'}</td>
              <td class="num">${x.per_hour ? fmt(x.per_hour, 0) + '/h' : '—'}</td>
            </tr>`;
          })
          .join('')}
      </table>
      <p class="note" style="margin-top:10px">Grouped from the ledger by match id. A rate needs
      five chests and ten minutes before it is shown; replay rows have no wall clock and are left out.</p>`
    : '<p class="note">No sessions yet. The first chest starts one.</p>';

  const recent = (live.recent || []).map((e) => `
    <div><span class="t">${new Date(e.at * 1000).toLocaleTimeString()}</span>
      <span class="k ${esc(e.kind)}">${esc(e.kind)}</span>${esc(e.detail)}</div>`).join('')
    || '<div class="note">Nothing yet. A chest read will appear here.</div>';

  return `
    <div class="stats" style="margin-bottom:12px">
      <div class="stat"><div class="k">this session</div>
        <div class="v">${fmt(s.chests)}</div><div class="n">${fmt(s.minutes)} min</div></div>
      <div class="stat"><div class="k">session rate</div>
        <div class="v">${s.per_hour ? fmt(s.per_hour, 0) : '—'}</div><div class="n">chests / hour</div></div>
      <div class="stat"><div class="k">all time</div>
        <div class="v">${fmt(t.chests)}</div><div class="n">${fmt(t.matches)} session(s)</div></div>
      <div class="stat"><div class="k">last chest</div>
        <div class="v" style="font-size:16px">${ago(s.last_hit)}</div><div class="n">${fmt(n50)} chests to 50%</div></div>
    </div>

    <div class="card">
      <h2>Sessions</h2>
      ${sessionRows}
    </div>

    <div class="card">
      <h2>Live pipeline</h2>
      <div class="grid g2">
        <div class="kv">
          <div class="k">status</div><div class="v">${esc(live.status)}</div>
          <div class="k">window</div><div class="v">${esc(live.window || 'not found')}</div>
          <div class="k">captures</div><div class="v">${fmt(live.captures)}</div>
          <div class="k">OCR runs</div><div class="v">${fmt(live.ocr_runs)}</div>
        </div>
        <div class="kv">
          <div class="k">last read</div><div class="v">${esc(live.last_text || '—')}</div>
          <div class="k">last OCR</div><div class="v">${live.ocr_ms ? live.ocr_ms + ' ms' : '—'}</div>
          <div class="k">to 50%</div><div class="v">${fmt(n50)} chests</div>
          <div class="k">hours</div><div class="v">${state.odds.hours_to_50 ? hours(state.odds.hours_to_50) : 'need more data'}</div>
        </div>
      </div>
      <div class="row-actions" style="margin-top:14px">
        <button class="action ghost" id="add-chest">+1 chest</button>
        <button class="action ghost" id="add-sprite">+1 sprite chest</button>
        <span class="note" style="align-self:center">Use these when the overlay misses one. Manual rows are marked as such.</span>
      </div>
    </div>

    <div class="card">
      <h2>Recent activity</h2>
      <div class="log">${recent}</div>
    </div>

    <div class="card">
      <h2>Ledger</h2>
      <table>
        <tr><th>container</th><th class="num">count</th></tr>
        <tr><td>Normal chest</td><td class="num">${fmt(t.normal)}</td></tr>
        <tr><td>Rare chest</td><td class="num">${fmt(t.rare)}</td></tr>
        <tr><td>Sprite chest</td><td class="num">${fmt(t.sprite)}</td></tr>
        ${t.unknown ? `<tr><td>Unclassified</td><td class="num">${fmt(t.unknown)}</td></tr>` : ''}
        <tr><td>Broken (smashed, not searched)</td><td class="num">${fmt(t.broken)}</td></tr>
      </table>
      <p class="note" style="margin-top:10px">
        Source: ${fmt(t.ocr)} live · ${fmt(t.manual)} manual · ${fmt(t.replay)} replay.
        The in-game quest counter only counts <i>searched</i> chests, which is why the
        broken row is kept separate.
      </p>
    </div>`;
}

function bindSession() {
  const add = async (kind) => {
    try {
      state = await post('/api/chest', { count: 1, kind });
      renderHeader();
      renderActive(true);
    } catch (e) { toast(e.message, true); }
  };
  const a = $('#add-chest');
  const b = $('#add-sprite');
  if (a) a.onclick = () => add('normal');
  if (b) b.onclick = () => add('sprite');
}

/* ------------------------------------------------------------------- setup */

function renderSetup() {
  const cfg = state.config;
  const roi = pendingRoi || cfg.roi;
  const live = state.live;
  setupDirty = false;

  return `
    <div class="card danger">
      <h2>What this app does, and what it will not do</h2>
      <p class="note" style="color:#e7c9c9">
        Doubloon reads pixels that are already on your screen. It does not read or write
        game memory, does not inject a DLL, does not hook the swap chain, and does not
        synthesise input. It is an unsigned process, so Easy Anti-Cheat can see that it is
        running — Epic explicitly declines to say whether any third-party tool can get you
        banned. Run Fortnite in <b>Windowed Fullscreen</b>: true exclusive fullscreen
        cannot be captured and the overlay cannot draw over it.
      </p>
    </div>

    <div class="card">
      <h2>1 · Calibrate the pop-up region</h2>
      <p class="note" style="margin-bottom:12px">
        Open Fortnite, grab a frame, then drag a box around the <b>+600 XP CHEST</b> pop-up.
        The box is stored as a fraction of the game's client area, so resolution and HUD
        scale changes do not break it.
      </p>
      <div class="stage" id="stage">
        <div class="placeholder" id="stage-note">No frame yet — press “Grab frame”.</div>
        <img id="frame" alt="" hidden>
        <div class="sel" id="sel"></div>
      </div>
      <div class="row-actions">
        <button class="action" id="grab">Grab frame</button>
        <button class="action ghost" id="save-roi" disabled>Save region</button>
        <button class="action ghost" id="test-read">Test read</button>
      </div>
      <div class="kv" style="margin-top:12px">
        <div class="k">region</div>
        <div class="v" id="roi-label">${roiLabel(roi)}</div>
        <div class="k">client size</div>
        <div class="v" id="client-label">—</div>
        <div class="k">test read</div>
        <div class="v" id="read-out">—</div>
      </div>
    </div>

    <div class="card">
      <h2>2 · Capture and overlay</h2>
      <div class="grid g3">
        <label class="field"><span>capture rate (Hz)</span>
          <input id="c-fps" type="number" min="1" max="60" value="${cfg.fps}"></label>
        <label class="field"><span>min gap between reads (ms)</span>
          <input id="c-settle" type="number" min="40" max="2000" step="10" value="${cfg.settle_ms}"></label>
        <label class="field"><span>min gap between chests (ms)</span>
          <input id="c-cooldown" type="number" min="500" max="10000" step="100" value="${cfg.cooldown_ms}"></label>
        <label class="field"><span>overlay</span>
          <select id="c-overlay">
            <option value="1" ${cfg.overlay ? 'selected' : ''}>on</option>
            <option value="0" ${cfg.overlay ? '' : 'selected'}>off</option>
          </select></label>
        <label class="field"><span>corner</span>
          <select id="c-corner">
            ${['top_left', 'top_right', 'bottom_left', 'bottom_right']
              .map((c) => `<option value="${c}" ${cfg.corner === c ? 'selected' : ''}>${c.replace('_', ' ')}</option>`)
              .join('')}
          </select></label>
        <label class="field"><span>OCR upscale</span>
          <input id="c-scale" type="number" min="1" max="5" value="${cfg.ocr_scale}"></label>
        <label class="field" style="grid-column:span 2"><span>window name (blank = auto-detect Fortnite)</span>
          <input id="c-window" type="text" value="${esc(cfg.window || '')}" placeholder="Fortnite"></label>
        <label class="field"><span>server port</span>
          <input type="text" value="${cfg.port}" disabled></label>
      </div>
      <div class="row-actions">
        <button class="action" id="save-cfg">Save settings</button>
        <span class="note" style="align-self:center">A lower rate is strictly better for fps; 12 Hz is already generous.</span>
      </div>
    </div>

    <div class="card">
      <h2>3 · Files</h2>
      <div class="kv">
        <div class="k">ledger</div><div class="v">${esc(state.app.ledger)}</div>
        <div class="k">config</div><div class="v">${esc(state.app.config)}</div>
        <div class="k">schedule</div><div class="v">${esc(state.season.schedule_source)}</div>
        <div class="k">dashboard</div><div class="v">${esc(state.app.origin)}</div>
      </div>
      ${(state.warnings || []).map((w) => `<div class="warn" style="margin-top:12px">${esc(w)}</div>`).join('')}
    </div>

    <div class="card">
      <h2>4 · Your data</h2>
      <p class="note" style="margin-bottom:12px">
        The ledger is the only copy of your history. Export it before moving machines or
        editing anything by hand; JSONL is the file the app itself reads, CSV is for a
        spreadsheet. Neither export changes what is stored.
      </p>
      <div class="row-actions">
        <a class="action ghost" href="${api('/api/export?format=jsonl')}" download>Export ledger (JSONL)</a>
        <a class="action ghost" href="${api('/api/export?format=csv')}" download>Export chests (CSV)</a>
        <button class="action ghost" id="copy-diag">Copy diagnostics</button>
      </div>
      <pre class="scan-text" id="diag" hidden></pre>
    </div>`;
}

const roiLabel = (r) =>
  `${(r.x * 100).toFixed(1)}%, ${(r.y * 100).toFixed(1)}% · ${(r.w * 100).toFixed(1)}% × ${(r.h * 100).toFixed(1)}%`;

function bindSetup() {
  const img = $('#frame');
  const sel = $('#sel');
  const stage = $('#stage');
  let drag = null;

  const paintSel = (x0, y0, x1, y1) => {
    const left = Math.min(x0, x1), top = Math.min(y0, y1);
    const w = Math.abs(x1 - x0), h = Math.abs(y1 - y0);
    sel.style.display = 'block';
    sel.style.left = left + 'px';
    sel.style.top = top + 'px';
    sel.style.width = w + 'px';
    sel.style.height = h + 'px';
  };

  stage.addEventListener('pointerdown', (e) => {
    if (img.hidden || !img.src) return;
    const r = img.getBoundingClientRect();
    drag = { r, x0: e.clientX - r.left, y0: e.clientY - r.top };
    stage.setPointerCapture(e.pointerId);
    paintSel(drag.x0, drag.y0, drag.x0, drag.y0);
    e.preventDefault();
  });

  stage.addEventListener('pointermove', (e) => {
    if (!drag) return;
    drag.x1 = e.clientX - drag.r.left;
    drag.y1 = e.clientY - drag.r.top;
    paintSel(drag.x0, drag.y0, drag.x1, drag.y1);
  });

  stage.addEventListener('pointerup', () => {
    if (!drag) return;
    const r = drag.r;
    const x1 = drag.x1 ?? drag.x0;
    const y1 = drag.y1 ?? drag.y0;
    const x = Math.min(drag.x0, x1) / r.width;
    const y = Math.min(drag.y0, y1) / r.height;
    const w = Math.abs(x1 - drag.x0) / r.width;
    const h = Math.abs(y1 - drag.y0) / r.height;
    drag = null;
    if (w < 0.02 || h < 0.01) {
      toast('That box is too small to read — drag a wider region.', true);
      sel.style.display = 'none';
      return;
    }
    pendingRoi = { x, y, w, h };
    setupDirty = true;
    $('#roi-label').textContent = roiLabel(pendingRoi);
    $('#save-roi').disabled = false;
  });

  $('#grab').onclick = async () => {
    const note = $('#stage-note');
    note.hidden = false;
    note.textContent = 'Grabbing a frame…';
    img.hidden = true;
    try {
      const frame = await fetch(api('/api/frame?ts=' + Date.now()), { cache: 'no-store' });
      if (!frame.ok) throw new Error(await frame.text());
      const blob = await frame.blob();
      let noteText = frame.headers.get('X-Doubloon-Note') || '';
      try { noteText = decodeURIComponent(noteText); } catch (_) { /* keep raw */ }
      const url = URL.createObjectURL(blob);
      img.onload = () => {
        note.hidden = true;
        img.hidden = false;
        $('#client-label').textContent = `${img.naturalWidth} × ${img.naturalHeight} · ${noteText}`;
        // Draw the current region so the user sees what is already stored.
        const r = img.getBoundingClientRect();
        const cur = pendingRoi || state.config.roi;
        paintSel(cur.x * r.width, cur.y * r.height, (cur.x + cur.w) * r.width, (cur.y + cur.h) * r.height);
        // A frame proves the capture path works, so allow a one-shot OCR test.
        $('#test-read').disabled = false;
        URL.revokeObjectURL(url);
      };
      img.src = url;
    } catch (e) {
      note.textContent = e.message;
      toast(e.message, true);
    }
  };

  $('#save-roi').onclick = async () => {
    if (!pendingRoi) return;
    try {
      const cfg = { ...collectConfig(), roi: pendingRoi };
      state = await post('/api/config', cfg);
      pendingRoi = null;
      toast('Region saved — the live pipeline picked it up.');
      renderHeader();
      renderActive(true);
    } catch (e) { toast(e.message, true); }
  };

  $('#test-read').onclick = async () => {
    const out = $('#read-out');
    out.textContent = 'reading…';
    try {
      const r = await post('/api/testread', {});
      out.textContent = r.ok
        ? `"${r.text || '(nothing)'}" → ${r.counted ? 'counted as ' + r.container : 'not a chest'} · ${r.ms} ms · ${r.roi.w}×${r.roi.h} · ${r.source === 'window' ? 'game surface' : 'desktop'}`
        : (r.error || 'failed');
      out.style.color = r.counted ? 'var(--green)' : 'var(--muted)';
      if (r.ok && !r.counted) {
        toast(
          r.source === 'desktop'
            ? 'That read came from the desktop, not the game window — the game may be minimised. Focus it and try again.'
            : 'It read text, but not a chest pop-up. Re-drag the box around the +XP CHEST line.',
          true,
        );
      }
    } catch (e) {
      out.textContent = e.message;
      out.style.color = 'var(--red)';
    }
  };

  $('#save-cfg').onclick = async () => {
    try {
      state = await post('/api/config', collectConfig());
      toast('Settings saved.');
      renderHeader();
      renderActive(true);
    } catch (e) { toast(e.message, true); }
  };

  for (const id of ['c-fps', 'c-settle', 'c-cooldown', 'c-overlay', 'c-corner', 'c-scale', 'c-window']) {
    const el = document.getElementById(id);
    if (el) el.addEventListener('input', () => { setupDirty = true; });
  }

  const diag = $('#copy-diag');
  if (diag) diag.onclick = async () => {
    const l = state.live;
    const text = [
      `Doubloon ${state.app.version}`,
      `season: ${state.season.label} (${state.season.schedule_source})`,
      `ledger: ${state.app.ledger}`,
      `capture: ${state.config.fps} Hz, ROI ${roiLabel(state.config.roi)}, scale ${state.config.ocr_scale}`,
      `overlay: ${state.config.overlay ? 'on' : 'off'} (${state.config.corner})`,
      `live: ${l.status} · window ${l.window || 'not found'} · ${fmt(l.captures)} captures · ${fmt(l.ocr_runs)} reads · last ${l.ocr_ms} ms`,
      `chests: ${fmt(state.totals.chests)} · passes: ${(state.passes || []).map((p) => `${p.id} ${p.level}/${p.target}`).join(', ')}`,
      l.last_text ? `last read: ${l.last_text}` : '',
      ...(state.warnings || []).map((w) => `warning: ${w}`),
    ].filter(Boolean).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      toast('Diagnostics copied — paste them anywhere for a bug report.');
    } catch (err) {
      const pre = $('#diag');
      pre.hidden = false;
      pre.textContent = text;
      toast('Clipboard blocked; the text is on screen so you can select it.', true);
    }
  };
}

function collectConfig() {
  const cfg = { ...state.config };
  cfg.fps = Number($('#c-fps').value) || cfg.fps;
  cfg.settle_ms = Number($('#c-settle').value) || cfg.settle_ms;
  cfg.cooldown_ms = Number($('#c-cooldown').value) || cfg.cooldown_ms;
  cfg.overlay = $('#c-overlay').value === '1';
  cfg.corner = $('#c-corner').value;
  cfg.ocr_scale = Number($('#c-scale').value) || cfg.ocr_scale;
  const w = $('#c-window').value.trim();
  cfg.window = w ? w : null;
  if (pendingRoi) cfg.roi = pendingRoi;
  return cfg;
}

/* ------------------------------------------------------------------ router */

/* ---------------------------------------------------------------- insights */

function donut(mix, total) {
  const R = 52;
  const C = 2 * Math.PI * R;
  let off = 0;
  const arcs = mix
    .map(([, n, color]) => {
      const len = total ? (n / total) * C : 0;
      const seg = `<circle r="${R}" cx="70" cy="70" stroke="${color}" stroke-dasharray="${len.toFixed(2)} ${(C - len).toFixed(2)}" stroke-dashoffset="${(-off).toFixed(2)}"></circle>`;
      off += len;
      return seg;
    })
    .join('');
  return `<svg class="chart donut" viewBox="0 0 140 140" role="img" aria-label="What you have been opening">
    <g transform="rotate(-90 70 70)">${arcs}</g>
    <text x="70" y="66" text-anchor="middle" class="total">${fmt(total)}</text>
    <text x="70" y="84" text-anchor="middle">chests</text>
  </svg>`;
}

function bars(values, labels, aria) {
  const W = 380, H = 160, pad = 24;
  const max = Math.max(1, ...values);
  const bw = (W - pad * 2) / Math.max(1, values.length);
  const rects = values
    .map((n, i) => {
      const h = n ? Math.max(3, (n / max) * (H - pad * 2)) : 1;
      const x = pad + i * bw + bw * 0.2;
      return `<rect class="chart-bar" x="${x.toFixed(1)}" y="${(H - pad - h).toFixed(1)}" width="${(bw * 0.6).toFixed(1)}" height="${h.toFixed(1)}" rx="2"><title>${n} chest${n === 1 ? '' : 's'}</title></rect>`;
    })
    .join('');
  const marks = labels
    .map((label, i) =>
      label
        ? `<text x="${(pad + i * bw + bw / 2).toFixed(1)}" y="${H - 6}" text-anchor="middle">${esc(label)}</text>`
        : '',
    )
    .join('');
  return `<svg class="chart" viewBox="0 0 ${W} ${H}" role="img" aria-label="${esc(aria)}">
    <line class="grid-line" x1="${pad}" y1="${H - pad}" x2="${W - pad}" y2="${H - pad}"></line>
    ${rects}${marks}
  </svg>`;
}

function hourBars(values, now) {
  const labels = values.map((_, i) => {
    // Every third hour counting back from now, so the gaps are even.
    if ((values.length - 1 - i) % 3 !== 0) return '';
    const t = new Date((now - (values.length - 1 - i) * 3600) * 1000);
    return String(t.getHours()).padStart(2, '0');
  });
  return bars(values, labels, 'Chests per hour, last twelve hours');
}

function dayBars(values, now) {
  const names = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const labels = values.map(
    (_, i) => names[new Date((now - (values.length - 1 - i) * 86400) * 1000).getDay()],
  );
  return bars(values, labels, 'Chests per day, last seven days');
}

function ring(owned, total) {
  const R = 52;
  const C = 2 * Math.PI * R;
  const len = total ? (owned / total) * C : 0;
  return `<svg class="chart donut ring" viewBox="0 0 140 140" role="img" aria-label="Collection completion">
    <g transform="rotate(-90 70 70)">
      <circle r="${R}" cx="70" cy="70" stroke="var(--line)"></circle>
      <circle class="value" r="${R}" cx="70" cy="70" stroke="var(--gold)" stroke-dasharray="${len.toFixed(2)} ${(C - len).toFixed(2)}"></circle>
    </g>
    <text x="70" y="66" text-anchor="middle" class="total">${fmt(owned)}</text>
    <text x="70" y="84" text-anchor="middle">of ${fmt(total)}</text>
  </svg>`;
}

function sessionCurve(values) {
  if (!values || values.length < 2) return '<p class="note">Not enough of a session yet.</p>';
  const W = 720, H = 190, pad = 28;
  // 8% headroom keeps a burst session (one vertical step, then flat) from
  // turning into a slab that fills the card.
  const peak = Math.max(1, ...values);
  const max = peak * 1.08;
  const pts = values.map((n, i) => [
    pad + (i / (values.length - 1)) * (W - pad * 2),
    H - pad - (n / max) * (H - pad * 2),
  ]);
  const line = pts.map((p, i) => `${i ? 'L' : 'M'}${p[0].toFixed(1)} ${p[1].toFixed(1)}`).join(' ');
  const last = pts[pts.length - 1];
  const area = `${line} L${last[0].toFixed(1)} ${H - pad} L${pad} ${H - pad} Z`;
  return `<svg class="chart" viewBox="0 0 ${W} ${H}" role="img" aria-label="Chests over this session">
    <defs><linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#f2c14e" stop-opacity=".18"></stop>
      <stop offset="100%" stop-color="#f2c14e" stop-opacity="0"></stop>
    </linearGradient></defs>
    <line class="grid-line" x1="${pad}" y1="${H - pad}" x2="${W - pad}" y2="${H - pad}"></line>
    <text x="${pad}" y="${pad - 10}">peak ${fmt(peak)}</text>
    <path d="${area}" fill="url(#fade)"></path>
    <path class="line" d="${line}"></path>
    <circle class="dot" cx="${last[0].toFixed(1)}" cy="${last[1].toFixed(1)}" r="3.5"></circle>
    <text x="${pad}" y="${H - 8}">start</text>
    <text x="${W - pad}" y="${H - 8}" text-anchor="end">now · ${fmt(values[values.length - 1])}</text>
  </svg>`;
}

function renderInsights() {
  const t = state.totals;
  const ins = state.insights || {};
  const now = state.now || Math.floor(Date.now() / 1000);
  const total = t.chests || 0;
  const mix = [
    ['Normal', t.normal || 0, 'var(--gold)'],
    ['Rare', t.rare || 0, 'var(--violet)'],
    ['Sprite', t.sprite || 0, 'var(--green)'],
    ['Broken (not searched)', t.broken || 0, 'var(--dim)'],
  ];
  const sum = mix.reduce((a, [, n]) => a + n, 0);
  const legend = mix
    .map(
      ([label, n, color]) =>
        `<div><i style="background:${color}"></i>${esc(label)}
          <b>${fmt(n)}${sum ? ' · ' + Math.round((n / sum) * 100) + '%' : ''}</b></div>`,
    )
    .join('');

  const ms = ins.milestones || [];
  const next = ins.milestone_next;
  const prev = ms.length ? ms[ms.length - 1] : 0;
  const span = next ? Math.max(1, next - prev) : 1;
  const frac = next ? Math.min(1, Math.max(0, (total - prev) / span)) : 1;
  const ladder = ins.ladder || [];
  const chips = ladder
    .map((m) => `<span class="chip ${ms.includes(m) ? 'on' : ''}">${fmt(m)}</span>`)
    .join('');

  const set = state.set;
  const closedTiers = (set.tiers || []).filter((x) => x.closed).length;
  const curve = ins.curve || [];

  if (!total) {
    return `
      <div class="card">
        <h2>Nothing to chart yet</h2>
        <p class="note">Open a chest in game and the graphs fill themselves in. Everything here is
        history: the overlay only ever shows the number, so the interesting things can wait
        until after the match.</p>
      </div>`;
  }

  return `
    <div class="stats" style="margin-bottom:12px">
      <div class="stat"><div class="k">today</div>
        <div class="v">${fmt(ins.today || 0)}</div><div class="n">chests since midnight</div></div>
      <div class="stat"><div class="k">this week</div>
        <div class="v">${fmt(ins.week || 0)}</div><div class="n">last 7 days</div></div>
      <div class="stat"><div class="k">day streak</div>
        <div class="v"><span class="flame">✦</span> ${fmt(ins.streak_days || 0)}</div>
        <div class="n">best ever ${fmt(ins.longest_streak || 0)}</div></div>
      <div class="stat"><div class="k">best run</div>
        <div class="v">${fmt(ins.best_streak || 0)}</div><div class="n">chests in a row</div></div>
    </div>

    <div class="charts">
      <div class="card">
        <h2>What you have been opening</h2>
        <div class="donut-wrap">${donut(mix, sum)}<div class="legend">${legend}</div></div>
      </div>
      <div class="card">
        <h2>Collection</h2>
        <div class="donut-wrap">${ring(set.owned, set.total)}
          <div class="legend">
            <div><i style="background:var(--gold)"></i>collected<b>${fmt(set.owned)}</b></div>
            <div><i style="background:var(--line)"></i>missing<b>${fmt(set.total - set.owned)}</b></div>
            <div><i style="background:transparent"></i>tiers closed<b>${fmt(closedTiers)}/${fmt((set.tiers || []).length)}</b></div>
          </div>
        </div>
      </div>
    </div>

    <div class="charts">
      <div class="card">
        <h2>Last 12 hours</h2>
        ${hourBars(ins.hourly || [], now)}
        <p class="note">Each bar is one hour. Gaps are you doing something else, which is allowed.</p>
      </div>
      <div class="card">
        <h2>Last 7 days</h2>
        ${dayBars(ins.daily || [], now)}
        <p class="note">Today is the last bar. A streak only needs one chest a day.</p>
      </div>
    </div>

    <div class="card">
      <h2>This session</h2>
      ${curve[curve.length - 1] ? sessionCurve(curve) : '<p class="note">No chests in this session yet. The curve draws itself as soon as one lands.</p>'}
      ${state.session.chests
        ? `<p class="note">Cumulative chests since the session started · ${fmt(state.session.chests)} in
           ${fmt(state.session.minutes)} min${state.session.per_hour ? ' · ' + fmt(state.session.per_hour, 0) + '/h' : ''}</p>`
        : ''}
    </div>

    <div class="card">
      <h2>Milestones</h2>
      ${next
        ? `<div class="bar"><div class="fill" style="width:${(frac * 100).toFixed(1)}%"></div></div>
           <p class="note">${fmt(total)} chests · ${fmt(Math.max(0, next - total))} to the ${fmt(next)} milestone</p>`
        : '<p class="sub">Every milestone unlocked. That is a lot of chests.</p>'}
      <div class="chips">${chips}</div>
    </div>`;
}

/* ------------------------------------------------------------- celebrations */

// A milestone crossed while the dashboard was closed still has to land when it
// is opened afterwards, so the baseline lives in the browser, not in the poll.
const CELEBRATED_KEY = 'doubloon.celebrated.v1';

function readCelebrated() {
  try {
    const raw = localStorage.getItem(CELEBRATED_KEY);
    const parsed = raw ? JSON.parse(raw) : null;
    if (!parsed) return null;
    return {
      milestones: Number(parsed.milestones) || 0,
      tiers: Array.isArray(parsed.tiers) ? parsed.tiers : [],
    };
  } catch (e) {
    return null;
  }
}

function writeCelebrated(value) {
  try {
    localStorage.setItem(CELEBRATED_KEY, JSON.stringify(value));
  } catch (e) {
    // A locked-down profile still gets celebrations while open; it just cannot
    // remember them across reloads.
  }
}

function confetti() {
  const layer = document.createElement('div');
  layer.className = 'confetti';
  const colors = ['#f2c14e', '#6ee7a8', '#b79cff', '#ffd166', '#ece7f5'];
  for (let i = 0; i < 48; i++) {
    const bit = document.createElement('i');
    bit.style.left = Math.random() * 100 + 'vw';
    bit.style.background = colors[i % colors.length];
    bit.style.animationDelay = (Math.random() * 0.3).toFixed(2) + 's';
    bit.style.animationDuration = (1.2 + Math.random() * 0.8).toFixed(2) + 's';
    bit.style.transform = `rotate(${Math.random() * 360}deg)`;
    layer.appendChild(bit);
  }
  document.body.appendChild(layer);
  setTimeout(() => layer.remove(), 2400);
}

function checkCelebrations() {
  const tiers = state.set?.tiers || [];
  const unlocked = state.insights?.milestones || [];
  const closed = tiers.filter((x) => x.closed).map((x) => x.key);
  const prev = readCelebrated();
  if (!prev) {
    writeCelebrated({ milestones: unlocked.length, tiers: closed });
    return;
  }
  const fresh = unlocked.slice(prev.milestones);
  const opened = closed.filter((k) => !prev.tiers.includes(k));
  const names = opened.map((k) => (tiers.find((t) => t.key === k) || {}).label || k);
  // Both can land in the same poll; one toast names both rather than one being
  // written to the baseline as celebrated without ever being said.
  if (fresh.length && opened.length) {
    toast(`${fmt(fresh[fresh.length - 1])} chests · ${names.join(' + ')} complete.`);
    confetti();
  } else if (fresh.length) {
    toast(`${fmt(fresh[fresh.length - 1])} chests. Milestone unlocked.`);
    confetti();
  } else if (opened.length) {
    toast(`${names.join(' + ')} complete.`);
    confetti();
  }
  if (
    fresh.length ||
    opened.length ||
    unlocked.length !== prev.milestones ||
    closed.length !== prev.tiers.length
  ) {
    writeCelebrated({ milestones: unlocked.length, tiers: closed });
  }
}

const renderers = {
  collection: renderCollection,
  passes: renderPasses,
  scan: renderScan,
  insights: renderInsights,
  odds: renderOdds,
  session: renderSession,
  setup: renderSetup,
};
const binders = {
  collection: bindCollection,
  passes: bindPasses,
  scan: bindScan,
  insights: () => {},
  odds: bindOdds,
  session: bindSession,
  setup: bindSetup,
};

function renderActive(force = false) {
  const el = document.getElementById(tab);
  if (!el) return;
  const interactive = INTERACTIVE_TABS.has(tab);
  if (interactive && el.dataset.ready === '1' && !force) {
    if (tab === 'odds') updateOdds();
    return;
  }
  el.innerHTML = renderers[tab]();
  el.dataset.ready = '1';
  binders[tab]();
  // The odds view's controls are static; its output is derived from them.
  if (tab === 'odds') updateOdds();
}

function switchTab(next) {
  tab = next;
  try { localStorage.setItem('doubloon.tab', next); } catch (e) { /* private mode */ }
  if (location.hash !== '#' + next) history.replaceState(null, '', '#' + next);
  $$('nav button').forEach((b) => {
    const on = b.dataset.tab === next;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', on ? 'true' : 'false');
  });
  $$('.tab').forEach((s) => s.classList.toggle('active', s.id === next));
  if (!state) return;
  const el = document.getElementById(next);
  // Odds, Setup, Passes and Scan keep their inputs/result; a tab switch is not
  // a reset.
  if (INTERACTIVE_TABS.has(next) && el.dataset.ready === '1' && !setupDirty) {
    el.dataset.ready = '0';
  }
  renderActive(next === 'collection' || next === 'session' || next === 'insights');
}

async function refresh(first = false) {
  try {
    state = await getState();
    $('#boot').hidden = true;
    $('#top').hidden = false;
    $('#tabs').hidden = false;
    renderHeader();
    if (tab === 'setup' && setupDirty) return;
    renderActive(first);
    checkCelebrations();
    if (first) {
      const left = $('#left');
      if (left) left.title = `${state.season.seconds_left} seconds left in the season`;
    }
  } catch (e) {
    // A restarted app hands out a new session path, so a tab left open goes
    // dead. Say so instead of quietly showing stale numbers.
    const pill = $('#status');
    if (pill && state) {
      pill.className = 'status error';
      pill.innerHTML = '<span class="dot"></span>offline';
    }
    if (first) {
      $('#boot').hidden = false;
      $('#boot').textContent = 'Opening the ledger… ' + e.message;
    }
  }
}

$$('nav button').forEach((b) => b.addEventListener('click', () => switchTab(b.dataset.tab)));

// Cross-tab links ("Open Setup", "Read from screen") live in rendered HTML, so
// one delegated listener owns them instead of every binder repeating it.
document.addEventListener('click', (e) => {
  const go = e.target.closest('[data-goto]');
  if (go) switchTab(go.dataset.goto);
});

// 1–7 switch tabs. Ignored while typing, so a pass level of 4 is still a 4.
document.addEventListener('keydown', (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const t = e.target;
  if (t && (t.tagName === 'INPUT' || t.tagName === 'SELECT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return;
  const n = Number(e.key);
  if (Number.isInteger(n) && n >= 1 && n <= TABS.length) {
    e.preventDefault();
    switchTab(TABS[n - 1]);
  }
});

// Back/forward between #tabs, and a link someone opened while the page is up.
window.addEventListener('hashchange', () => {
  const next = location.hash.replace('#', '');
  if (TABS.includes(next) && next !== tab) switchTab(next);
});

document.addEventListener('visibilitychange', () => {
  if (!document.hidden) refresh();
});

switchTab(tab);
refresh(true);
setInterval(() => { if (!document.hidden) refresh(); }, 2000);
