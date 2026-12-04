'use strict';

/* Doubloon's dashboard. No framework, no bundler: the server ships these files
   from the binary and the browser does the rest. The Scan tab lives in scan.js. */

const TOKEN = location.pathname.split('/')[2] || '';
const api = (p) => `/s/${TOKEN}${p}`;

const TABS = [
  'overview', 'plan', 'collection', 'passes', 'quests', 'history', 'session',
  'insights', 'odds', 'replay', 'locker', 'scan', 'setup',
];
const TAB_META = {
  overview: ['Mission control', 'Overview'],
  plan: ['The plan', 'Captain’s Table'],
  collection: ['The set', 'Collection'],
  passes: ['Season tracks', 'Passes'],
  quests: ['Objectives', 'Quests'],
  history: ['Every read', 'History'],
  session: ['Right now', 'Session'],
  insights: ['Patterns', 'Insights'],
  replay: ['Correction layer', 'Replay studio'],
  odds: ['The long tail', 'Odds lab'],
  locker: ['Your collection', 'Locker'],
  scan: ['Read the screen', 'Scan'],
  setup: ['Instrumentation', 'Setup'],
};
// Tabs whose controls (or scan result) hold state: the poll must not re-render
// them. Scan is here because re-rendering reloads its capture image, Locker and
// Quests keep a search box and a list fetched on demand.
const INTERACTIVE_TABS = new Set(['odds', 'setup', 'passes', 'quests', 'scan', 'locker', 'history', 'replay', 'plan']);

let state = null;
let tab = (() => {
  // A link to #passes or #scan is the user asking for that tab; otherwise the
  // last tab they were on.
  const hash = location.hash.replace('#', '');
  if (TABS.includes(hash)) return hash;
  // The relaunch has a new front door. Existing installs may have saved the
  // old Collection tab, so the first visit after this build opens Overview
  // once; after that, the user's own last tab wins again.
  try {
    if (!localStorage.getItem('doubloon.launch.v1')) {
      localStorage.setItem('doubloon.launch.v1', '1');
      return 'overview';
    }
  } catch (e) { /* private mode */ }
  try {
    const saved = localStorage.getItem('doubloon.tab');
    if (TABS.includes(saved)) return saved;
  } catch (e) { /* private mode */ }
  return 'overview';
})();
let pendingRoi = null;
let calibTimer = null;
let calibAppliedAt = 0;
let setupDirty = false;
let oddsInputs = null;
// The revision and minute that the last quiet-tab render was built from. The
// server derives everything historical from the ledger, so a poll with the same
// revision inside the same minute cannot have new history to draw.
let lastRenderKey = '';
let lastHistoryRev = null;
let lastPlanRev = null;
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
  const text = await r.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch (e) { /* a size limit or proxy error is plain text */ }
  if (!r.ok) throw new Error((data && data.error) || text.trim() || `HTTP ${r.status}`);
  if (data && data.ok === false) throw new Error(data.error || 'request failed');
  return data;
}

/* ------------------------------------------------------------------ header */

function renderHeader() {
  const s = state.season;
  $('#season').innerHTML =
    `<b>${esc(s.label)}</b><span>ends ${esc(s.end_label)}</span>` +
    `<strong id="left">${countdown(s.seconds_left)}</strong><span>left</span>`;
  const st = $('#status');
  st.className = 'status ' + state.live.status;
  st.innerHTML = `<span class="dot"></span>${esc(state.live.status)}`;
  const meta = TAB_META[tab] || TAB_META.overview;
  const eyebrow = $('#page-eyebrow');
  const title = $('#page-title');
  if (eyebrow) eyebrow.textContent = meta[0];
  if (title) title.textContent = meta[1];
  document.title = `Doubloon — ${meta[1]}`;
  const total = $('#side-total');
  const last = $('#side-last');
  // Battle-royale chests already include BR replay rows; Reload and Blitz are
  // counted under their own keys. Lifetime is every chest the ledger holds.
  if (total) total.textContent = fmt((state.totals.chests || 0) + (state.totals.reload || 0) + (state.totals.blitz || 0));
  if (last) last.textContent = ago(state.session.last_hit);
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
  const secondsLeft = Math.max(0, state.season.seconds_left || 0);
  const daysLeft = secondsLeft / 86400;
  const seasonOpen = secondsLeft > 0;
  const levelsLeft = passes.reduce((n, p) => n + (p.left || 0), 0);
  const levelsTotal = passes.reduce((n, p) => n + (p.target || 0), 0);
  const levelsDone = Math.max(0, levelsTotal - levelsLeft);
  const overall = levelsTotal ? (levelsDone / levelsTotal) * 100 : 0;
  // Use the real remaining fraction, not a rounded-up day count: at 2d 15h,
  // dividing by 3 understates the daily pace the player actually needs.
  const pace = seasonOpen ? levelsLeft / daysLeft : levelsLeft;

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
    <div class="panel pass-plan">
      <div>
        <span class="kicker">Season runway</span>
        <h2>${seasonOpen ? `${esc(left)} of runway` : 'The season is over'}</h2>
        <p class="note">Three tracks share one XP pool. ${levelsLeft
          ? seasonOpen
            ? `${plural(levelsLeft, 'level')} left across all three — about <b>${fmt(pace, 1)} levels/day</b> if you want every track finished.`
            : `${plural(levelsLeft, 'level')} left across all three — the season has closed with work still on the table.`
          : 'Every track is at its target. What is left is surplus.'}</p>
      </div>
      <div class="pass-plan-meter">
        <div class="pass-plan-top"><span>${fmt(levelsDone)} / ${fmt(levelsTotal)} levels</span><b>${fmt(overall, 0)}%</b></div>
        <div class="goal-track"><i style="width:${Math.min(100, overall).toFixed(1)}%"></i></div>
        <div class="pass-plan-foot"><span>${seasonOpen ? `${fmt(levelsLeft)} left` : 'season closed'}</span><span>${levelsLeft ? 'every day counts' : 'nothing due'}</span></div>
      </div>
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
        Open Fortnite, press <b>Calibrate automatically</b>, then open a chest. Doubloon
        watches the whole game window until a <b>+XP / CHEST</b> pop-up appears, reads its
        position and saves that region — no need to time the button press. If no pop-up
        shows up, grab a frame and drag the box yourself: the manual box is the fallback.
        The region is stored as a fraction of the client area, so resolution and HUD-scale
        changes do not break it.
      </p>
      <div class="stage" id="stage">
        <div class="placeholder" id="stage-note">No frame yet — press “Grab frame”.</div>
        <img id="frame" alt="" hidden>
        <div class="sel" id="sel"></div>
      </div>
      <div class="row-actions">
        <button class="action" id="grab">Grab frame</button>
        <button class="action ghost" id="auto-roi">Calibrate automatically</button>
        <button class="action ghost" id="calib-stop" hidden>Stop watching</button>
        <button class="action ghost" id="save-roi" disabled>Save region</button>
        <button class="action ghost" id="test-read">Test read</button>
      </div>
      <div class="note" id="calib-state" style="margin-top:10px" hidden></div>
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
        <label class="field"><span>live game mode</span>
          <select id="c-mode">
            ${['br', 'reload', 'blitz'].map((m) => `<option value="${m}" ${cfg.game_mode === m ? 'selected' : ''}>${m === 'br' ? 'battle royale' : m}</option>`).join('')}
          </select></label>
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
      <h2>3 · Pace goals</h2>
      <p class="note" style="margin-bottom:12px">These are the two targets the Overview measures against. They are
      pace cues, not a rule: a session can end whenever you want. The weekly number is a rolling seven days,
      the same window the Insights tab uses.</p>
      <div class="grid g2">
        <label class="field"><span>chests per day</span>
          <input id="c-daily-goal" type="number" min="1" max="500" value="${cfg.daily_goal || 10}"></label>
        <label class="field"><span>chests per week</span>
          <input id="c-weekly-goal" type="number" min="1" max="5000" value="${cfg.weekly_goal || 50}"></label>
      </div>
      <p class="hint">Defaults: 10 a day, 50 a week. Progress and streaks live on Overview.</p>
    </div>

    <div class="card">
      <h2>4 · Files</h2>
      <div class="kv">
        <div class="k">ledger</div><div class="v">${esc(state.app.ledger)}</div>
        <div class="k">config</div><div class="v">${esc(state.app.config)}</div>
        <div class="k">schedule</div><div class="v">${esc(state.season.schedule_source)}</div>
        <div class="k">dashboard</div><div class="v">${esc(state.app.origin)}</div>
      </div>
      ${(state.warnings || []).map((w) => `<div class="warn" style="margin-top:12px">${esc(w)}</div>`).join('')}
    </div>

    <div class="card">
      <h2>5 · Your data</h2>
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

function paintCalib(s) {
  const el = document.getElementById('calib-state');
  const stop = document.getElementById('calib-stop');
  if (!el) return;
  if (!s) {
    el.hidden = true;
    if (stop) stop.hidden = true;
    return;
  }
  if (s.found) {
    el.hidden = false;
    el.textContent = `Found “${s.found.text}” · ${s.found.confidence}% confident · region saved.`;
    el.style.color = 'var(--green)';
  } else if (s.watching) {
    el.hidden = false;
    el.textContent = `Watching the game window… attempt ${fmt(s.attempts)} · ${s.seconds_left} s left. Open a chest now.`;
    el.style.color = 'var(--muted)';
  } else if (s.error) {
    el.hidden = false;
    el.textContent = s.error;
    el.style.color = 'var(--red)';
  } else {
    el.hidden = true;
  }
  if (stop) stop.hidden = !s.watching;
}

async function applyCalibration(found) {
  try {
    const res = await fetch(api('/api/state'), { cache: 'no-store' });
    if (res.ok) state = await res.json();
  } catch (err) {
    /* the region is saved server-side; the panel catches up on the next poll */
  }
  paintCalib({ watching: false, found });
  toast(`Chest region found around “${found.text}” (${found.confidence}% confident) — saved.`);
  renderHeader();
  renderActive(true);
  setTimeout(() => document.getElementById('grab')?.click(), 80);
}

function startCalibPolling() {
  if (calibTimer) return;
  calibTimer = setInterval(async () => {
    try {
      const res = await fetch(api('/api/calibrate'), { cache: 'no-store' });
      if (!res.ok) return;
      const s = await res.json();
      paintCalib(s);
      if (s.found && calibAppliedAt !== s.started_at) {
        calibAppliedAt = s.started_at;
        clearInterval(calibTimer);
        calibTimer = null;
        await applyCalibration(s.found);
      } else if (!s.watching) {
        clearInterval(calibTimer);
        calibTimer = null;
      }
    } catch (err) {
      /* keep polling; a dropped request is not a failed calibration */
    }
  }, 1500);
}

async function refreshCalib() {
  try {
    const res = await fetch(api('/api/calibrate'), { cache: 'no-store' });
    if (!res.ok) return;
    const s = await res.json();
    paintCalib(s);
    if (s.watching) startCalibPolling();
    if (s.found && calibAppliedAt !== s.started_at) {
      calibAppliedAt = s.started_at;
      await applyCalibration(s.found);
    }
  } catch (err) {
    /* the status line simply stays hidden */
  }
}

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

  // Reading the whole window is the difference between setup and a drag. It
  // uses the same print-window grab as the frame, so the browser being in front
  // is irrelevant; the manual box below stays the fallback.
  $('#auto-roi').onclick = async () => {
    const button = $('#auto-roi');
    button.disabled = true;
    try {
      const s = await post('/api/calibrate', {});
      paintCalib(s);
      if (s.watching) {
        calibAppliedAt = 0;
        startCalibPolling();
        toast('Watching for a chest pop-up — open a chest now.');
      }
    } catch (err) {
      toast(err.message, true);
    } finally {
      button.disabled = false;
    }
  };

  $('#calib-stop').onclick = async () => {
    try {
      const s = await post('/api/calibrate/stop', {});
      paintCalib(s);
      if (calibTimer) {
        clearInterval(calibTimer);
        calibTimer = null;
      }
      toast('Stopped watching. Nothing was saved.');
    } catch (err) {
      toast(err.message, true);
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

  for (const id of ['c-fps', 'c-settle', 'c-cooldown', 'c-overlay', 'c-corner', 'c-scale', 'c-window', 'c-daily-goal', 'c-weekly-goal']) {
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
      `capture: ${state.config.fps} Hz, ROI ${roiLabel(state.config.roi)}, scale ${state.config.ocr_scale}, mode ${state.config.game_mode}`,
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

  refreshCalib();
}

function collectConfig() {
  const cfg = { ...state.config };
  cfg.fps = Number($('#c-fps').value) || cfg.fps;
  cfg.settle_ms = Number($('#c-settle').value) || cfg.settle_ms;
  cfg.cooldown_ms = Number($('#c-cooldown').value) || cfg.cooldown_ms;
  cfg.overlay = $('#c-overlay').value === '1';
  cfg.corner = $('#c-corner').value;
  cfg.ocr_scale = Number($('#c-scale').value) || cfg.ocr_scale;
  cfg.daily_goal = Number($('#c-daily-goal')?.value) || cfg.daily_goal;
  cfg.weekly_goal = Number($('#c-weekly-goal')?.value) || cfg.weekly_goal;
  if ($('#c-mode')) cfg.game_mode = $('#c-mode').value;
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
  // Broken is a disposition, not a fourth container type: those rows are
  // already inside normal/rare/sprite. Adding a broken slice made this donut
  // total 1,091 while the rest of the app said 1,046.
  const mix = [
    ['Normal', t.normal || 0, 'var(--gold)'],
    ['Rare', t.rare || 0, 'var(--violet)'],
    ['Sprite', t.sprite || 0, 'var(--green)'],
    ...(t.unknown ? [['Unclassified', t.unknown, 'var(--dim)']] : []),
  ];
  const legend = mix
    .map(
      ([label, n, color]) =>
        `<div><i style="background:${color}"></i>${esc(label)}
          <b>${fmt(n)}${total ? ' · ' + Math.round((n / total) * 100) + '%' : ''}</b></div>`,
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
    return `${weekReviewHtml()}
      <div class="card">
        <h2>Nothing to chart yet</h2>
        <p class="note">Open a chest in game and the graphs fill themselves in. Everything here is
        history: the overlay only ever shows the number, so the interesting things can wait
        until after the match.</p>
      </div>`;
  }

  return `
    ${weekReviewHtml()}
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
      ${t.reload || t.blitz
        ? `<div class="stat"><div class="k">reload · blitz</div>
            <div class="v">${fmt(t.reload || 0)} · ${fmt(t.blitz || 0)}</div>
            <div class="n">counted apart from the goal</div></div>`
        : ''}
    </div>

    <div class="charts">
      <div class="card">
        <h2>What you have been opening</h2>
        <div class="donut-wrap">${donut(mix, total)}<div class="legend">${legend}</div></div>
        ${t.broken ? `<p class="note" style="margin-top:10px">Of these, ${fmt(t.broken)} were
          smashed and not searched. They are counted in their type above, not as a separate slice.</p>` : ''}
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
      <h2>When you play</h2>
      ${bars(
        ins.hours || [],
        (ins.hours || []).map((_, i) => (i % 3 === 0 ? String(i).padStart(2, '0') : '')),
        'Chests by hour of day, all history',
      )}
      <p class="note">Every chest in the ledger, bucketed by local hour — a habit, not a rate.${
        ins.best_day
          ? ` Best day: ${new Date(ins.best_day.at * 1000).toLocaleDateString()} with ${fmt(
              ins.best_day.chests,
            )} chests.`
          : ''
      }</p>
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
      // Older baselines predate pass celebrations. null means "baseline them
      // silently on this load" instead of celebrating old completions.
      passes: Array.isArray(parsed.passes) ? parsed.passes : null,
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

const sameList = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

function checkCelebrations() {
  const tiers = state.set?.tiers || [];
  const unlocked = state.insights?.milestones || [];
  const closed = tiers.filter((x) => x.closed).map((x) => x.key);
  // A pass celebrates when its level reaches the track length. The token has no
  // pass and is deliberately never part of this: it is a one-off prize, not a
  // track with a last reward, and celebrating a lottery hit would imply progress.
  const complete = (state.passes || []).filter((p) => p.target > 0 && p.level >= p.target);
  const done = complete.map((p) => p.id);
  const baseline = { milestones: unlocked.length, tiers: closed, passes: done };
  const prev = readCelebrated();
  // The first load only records what is already true. A baseline from before
  // pass celebrations has no `passes` list; it is treated the same way, so an
  // upgrade does not announce every pass that was already finished.
  if (!prev) {
    writeCelebrated(baseline);
    return;
  }
  const fresh = unlocked.slice(prev.milestones);
  const opened = closed.filter((k) => !prev.tiers.includes(k));
  const finished = prev.passes === null ? [] : complete.filter((p) => !prev.passes.includes(p.id));
  const names = opened.map((k) => (tiers.find((t) => t.key === k) || {}).label || k);
  const completedNames = [...names, ...finished.map((p) => p.label || p.id)];
  // A chest milestone, a collection tier and a pass can all land in the same
  // poll; one toast names all of them rather than one being written to the
  // baseline as celebrated without ever being said.
  const latest = fresh.length ? fmt(fresh[fresh.length - 1]) : '';
  const message = fresh.length
    ? completedNames.length
      ? `${latest} chests · ${completedNames.join(' + ')} complete.`
      : `${latest} chests. Milestone unlocked.`
    : completedNames.length
      ? `${completedNames.join(' + ')} complete.`
      : '';
  if (message) {
    toast(message);
    confetti();
  }
  // A pass reset, a longer track or a new season moves the baseline without a
  // celebration. Comparing the stored lists with the truth catches each one, and
  // a legacy baseline gains its `passes` list here without ever firing.
  if (
    prev.milestones !== baseline.milestones ||
    !sameList(prev.tiers, closed) ||
    prev.passes === null ||
    !sameList(prev.passes || [], done)
  ) {
    writeCelebrated(baseline);
  }
}

const renderers = {
  overview: () => DoubloonOverview.render(),
  plan: () => DoubloonPlan.render(),
  collection: renderCollection,
  passes: renderPasses,
  // Scan and Locker live in their own scripts, loaded after this file.
  scan: () => DoubloonScan.render(),
  locker: () => DoubloonLocker.render(),
  quests: () => DoubloonQuests.render(),
  insights: renderInsights,
  history: () => DoubloonHistory.render(),
  replay: () => DoubloonReplay.render(),
  odds: renderOdds,
  // Session lives in session.js, loaded after this file.
  session: () => DoubloonSession.render(),
  setup: renderSetup,
};
const binders = {
  overview: () => DoubloonOverview.bind(),
  plan: () => DoubloonPlan.bind(),
  collection: bindCollection,
  passes: bindPasses,
  scan: () => DoubloonScan.bind(),
  locker: () => DoubloonLocker.bind(),
  quests: () => DoubloonQuests.bind(),
  insights: () => {},
  history: () => DoubloonHistory.bind(),
  replay: () => DoubloonReplay.bind(),
  odds: bindOdds,
  session: () => DoubloonSession.bind(),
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
  if (next === 'history') lastHistoryRev = state?.rev ?? null;
  if (next === 'plan') lastPlanRev = state?.rev ?? null;
  $$('nav button').forEach((b) => {
    const on = b.dataset.tab === next;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', on ? 'true' : 'false');
  });
  $$('.tab').forEach((s) => s.classList.toggle('active', s.id === next));
  // Tabs can be much taller than the viewport. Keeping the old scroll offset
  // made a fresh tab open halfway down its own headline.
  window.scrollTo(0, 0);
  if (!state) return;
  const el = document.getElementById(next);
  // Odds, Setup, Passes and Scan keep their inputs/result; a tab switch is not
  // a reset.
  if (INTERACTIVE_TABS.has(next) && el.dataset.ready === '1' && !setupDirty) {
    el.dataset.ready = '0';
  }
  // Quests are fetched on demand, so a tab switch must re-read them: Scan can
  // have found new candidates while this tab was closed. One fetch here (the
  // bind path does not fetch once it has a list) keeps it out of the poll.
  if (next === 'quests' && typeof DoubloonQuests !== 'undefined') DoubloonQuests.refresh();
  renderHeader();
  renderActive(next === 'overview' || next === 'collection' || next === 'session' || next === 'insights');
}

async function refresh(first = false) {
  try {
    state = await getState();
    $('#boot').hidden = true;
    $('#app').hidden = false;
    $('#top').hidden = false;
    $('#tabs').hidden = false;
    renderHeader();
    // The journal is interactive, so the normal poll skips its redraw. Keep its
    // data current when the ledger revision changes without touching filters.
    if (tab === 'history') {
      if (lastHistoryRev === null) lastHistoryRev = state.rev;
      else if (state.rev !== lastHistoryRev) {
        lastHistoryRev = state.rev;
        if (!first) DoubloonHistory.poll();
      }
    }
    // The table keeps a slider and its DOM; tick the clocks every poll and
    // redraw only when the ledger (and therefore the plan) changed.
    if (tab === 'plan' && typeof DoubloonPlan !== 'undefined') {
      DoubloonPlan.tick();
      if (lastPlanRev === null) lastPlanRev = state.rev;
      else if (state.rev !== lastPlanRev) {
        lastPlanRev = state.rev;
        if (!first) DoubloonPlan.poll();
      }
    }
    if (tab === 'setup' && setupDirty) return;
    // Collection, Insights and Session contain no controlled inputs, so an
    // unchanged revision and minute means the DOM is already right. Redrawing
    // them every two seconds rebuilt the same SVGs and tables for nothing.
    const quietTab = tab === 'overview' || tab === 'collection' || tab === 'insights' || tab === 'session';
    const renderKey = `${state.rev}:${Math.floor((state.now || 0) / 60)}`;
    if (!first && quietTab && renderKey === lastRenderKey) return;
    lastRenderKey = renderKey;
    renderActive(first);
    checkCelebrations();
    checkGoals();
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

/* --------------------------------------------------------------- appearance */

const ACCENTS = ['gold', 'emerald', 'cyan', 'violet'];
const LOOK_KEY = 'doubloon.look.v1';

function loadAppearance() {
  let saved = {};
  try { saved = JSON.parse(localStorage.getItem(LOOK_KEY) || '{}') || {}; } catch (e) { /* private mode */ }
  const accent = ACCENTS.includes(saved.accent) ? saved.accent : 'gold';
  document.body.dataset.accent = accent;
  document.body.classList.toggle('compact', !!saved.compact);
  document.body.classList.toggle('reduce-motion', !!saved.motion);
  const compact = $('#compact-toggle');
  const motion = $('#motion-toggle');
  if (compact) compact.checked = !!saved.compact;
  if (motion) motion.checked = !!saved.motion;
  $$('#appearance [data-accent]').forEach((swatch) => {
    swatch.setAttribute('aria-pressed', swatch.dataset.accent === accent ? 'true' : 'false');
  });
}

function saveLook(patch) {
  let saved = {};
  try { saved = JSON.parse(localStorage.getItem(LOOK_KEY) || '{}') || {}; } catch (e) { /* private mode */ }
  saved = { ...saved, ...patch };
  try { localStorage.setItem(LOOK_KEY, JSON.stringify(saved)); } catch (e) { /* private mode */ }
  loadAppearance();
}

function setAccent(accent) {
  if (!ACCENTS.includes(accent)) return;
  saveLook({ accent });
  toast(`Accent set to ${accent}.`);
}

/* -------------------------------------------------------------------- goals */

const GOAL_KEY = 'doubloon.goals.v1';

function localDayKey(t = Date.now()) {
  const d = new Date(t);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

function localWeekKey(t = Date.now()) {
  const d = new Date(t);
  const day = (d.getDay() + 6) % 7; // Monday starts the week
  d.setDate(d.getDate() - day);
  return localDayKey(d.getTime());
}

function checkGoals() {
  if (!state || !state.insights) return;
  const cfg = state.config || {};
  const dailyGoal = Math.max(1, Number(cfg.daily_goal) || 10);
  const weeklyGoal = Math.max(1, Number(cfg.weekly_goal) || 50);
  const today = Number(state.insights.today) || 0;
  const week = Number(state.insights.week) || 0;
  const dayKey = localDayKey();
  const weekKey = localWeekKey();
  let prev = null;
  try { prev = JSON.parse(localStorage.getItem(GOAL_KEY) || 'null'); } catch (e) { /* private mode */ }
  if (!prev) {
    try { localStorage.setItem(GOAL_KEY, JSON.stringify({ day: dayKey, week: weekKey })); } catch (e) { /* private mode */ }
    return;
  }
  if (today >= dailyGoal && prev.day !== dayKey) {
    toast(`${fmt(today)} chests today — daily goal cleared.`);
    confetti();
    prev.day = dayKey;
  }
  if (week >= weeklyGoal && prev.week !== weekKey) {
    toast(`${fmt(week)} chests this week — weekly goal cleared.`);
    confetti();
    prev.week = weekKey;
  }
  try { localStorage.setItem(GOAL_KEY, JSON.stringify(prev)); } catch (e) { /* private mode */ }
}

/* ---------------------------------------------------------------- quick ops */

async function addChest(kind = 'normal') {
  try {
    state = await post('/api/chest', { count: 1, kind });
    renderHeader();
    // Do not wipe a transcript, a scan result or a half-edited setup when the
    // command palette adds a chest from those tabs. Their next visit redraws.
    if (!INTERACTIVE_TABS.has(tab) || tab === 'history' || tab === 'plan') renderActive(true);
    toast(`+1 ${kind === 'sprite' ? 'sprite chest' : 'chest'} added.`);
  } catch (e) {
    toast(e.message, true);
  }
}

async function toggleOverlay() {
  try {
    const enabled = !state.config.overlay;
    state = await post('/api/overlay', { enabled });
    renderHeader();
    if (!INTERACTIVE_TABS.has(tab) || tab === 'history') renderActive(true);
    toast(`Overlay ${enabled ? 'on' : 'off'}.`);
  } catch (e) {
    toast(e.message, true);
  }
}

async function startCalibration() {
  switchTab('setup');
  const el = $('#setup');
  if (el) el.dataset.ready = '0';
  renderActive(true);
  try {
    await post('/api/calibrate', {});
    toast('Watching the game window — open a chest now.');
    if (typeof refreshCalib === 'function') refreshCalib();
  } catch (e) {
    toast(e.message, true);
  }
}

/* ------------------------------------------------------------- command deck */

let paletteIndex = 0;
let paletteItems = [];

function paletteCommands() {
  const cmds = TABS.map((id) => ({
    label: `Go to ${TAB_META[id][1]}`,
    hint: TAB_META[id][0],
    group: 'Navigate',
    run: () => switchTab(id),
  }));
  cmds.push(
    { label: 'Add one chest', hint: 'Manual correction', group: 'Act', run: () => addChest('normal') },
    { label: 'Add one sprite chest', hint: 'Manual correction', group: 'Act', run: () => addChest('sprite') },
    { label: 'Start automatic calibration', hint: 'Setup', group: 'Act', run: startCalibration },
    { label: 'Stop calibration', hint: 'Setup', group: 'Act', run: async () => {
      try { const s = await post('/api/calibrate/stop', {}); paintCalib?.(); toast('Calibration stopped.'); } catch (e) { toast(e.message, true); }
    } },
    { label: 'Toggle overlay', hint: 'On / off', group: 'Act', run: toggleOverlay },
    { label: 'Import a replay', hint: 'Correct a finished match', group: 'Act', run: () => { switchTab('replay'); requestAnimationFrame(() => $('#r-text')?.focus()); } },
    { label: 'Export ledger (JSONL)', hint: 'Download', group: 'Data', run: () => { window.location.href = api('/api/export?format=jsonl'); } },
    { label: 'Export chests (CSV)', hint: 'Download', group: 'Data', run: () => { window.location.href = api('/api/export?format=csv'); } },
    { label: 'Appearance: gold', hint: 'Accent', group: 'Look', run: () => setAccent('gold') },
    { label: 'Appearance: emerald', hint: 'Accent', group: 'Look', run: () => setAccent('emerald') },
    { label: 'Appearance: cyan', hint: 'Accent', group: 'Look', run: () => setAccent('cyan') },
    { label: 'Appearance: violet', hint: 'Accent', group: 'Look', run: () => setAccent('violet') },
  );
  return cmds;
}

function paintPalette(query = '') {
  const q = query.trim().toLowerCase();
  paletteItems = paletteCommands().filter((c) =>
    !q || `${c.label} ${c.hint} ${c.group}`.toLowerCase().includes(q));
  paletteIndex = Math.min(paletteIndex, Math.max(0, paletteItems.length - 1));
  const list = $('#cmdk-list');
  if (!list) return;
  list.innerHTML = paletteItems.length
    ? paletteItems.map((c, i) => `<button id="cmdk-opt-${i}" class="cmdk-item ${i === paletteIndex ? 'on' : ''}" data-cmd="${i}" role="option" aria-selected="${i === paletteIndex}">
        <span class="cmdk-ico">${i === paletteIndex ? '▸' : '·'}</span>
        <span class="cmdk-label">${esc(c.label)}<small>${esc(c.hint)}</small></span>
        <span class="cmdk-group">${esc(c.group)}</span></button>`).join('')
    : '<div class="cmdk-empty">No command matches that.</div>';
  const input = $('#cmdk-input');
  if (input) input.setAttribute('aria-activedescendant', paletteItems.length ? `cmdk-opt-${paletteIndex}` : '');
  const selected = list.querySelector('.cmdk-item.on');
  if (selected) {
    const item = selected.getBoundingClientRect();
    const visible = list.getBoundingClientRect();
    if (item.top < visible.top) list.scrollTop -= visible.top - item.top;
    else if (item.bottom > visible.bottom) list.scrollTop += item.bottom - visible.bottom;
  }
}

let paletteReturnFocus = null;

function openPalette() {
  const el = $('#cmdk');
  if (!el) return;
  paletteReturnFocus = document.activeElement;
  el.hidden = false;
  document.body.classList.add('modal-open');
  const input = $('#cmdk-input');
  input.value = '';
  paletteIndex = 0;
  paintPalette('');
  input.focus();
}

function closePalette() {
  const el = $('#cmdk');
  if (el) el.hidden = true;
  document.body.classList.remove('modal-open');
  if (paletteReturnFocus && paletteReturnFocus !== document.body && document.contains(paletteReturnFocus)) {
    paletteReturnFocus.focus();
  } else {
    $('#command-btn')?.focus();
  }
  paletteReturnFocus = null;
}

function runPalette(i) {
  const cmd = paletteItems[i];
  if (!cmd) return;
  closePalette();
  cmd.run();
}

function bindChrome() {
  $$('#tabs button[data-tab]').forEach((button) => {
    const panel = document.getElementById(button.dataset.tab);
    const id = `tab-${button.dataset.tab}`;
    button.id = id;
    button.setAttribute('aria-controls', button.dataset.tab);
    if (panel) panel.setAttribute('aria-labelledby', id);
  });
  $('#command-btn')?.addEventListener('click', openPalette);
  $('#cmdk')?.addEventListener('click', (e) => {
    if (e.target.id === 'cmdk') closePalette();
    const item = e.target.closest('[data-cmd]');
    if (item) runPalette(Number(item.dataset.cmd));
  });
  $('#cmdk-input')?.addEventListener('input', (e) => {
    paletteIndex = 0;
    paintPalette(e.target.value);
  });
  $('#appearance-btn')?.addEventListener('click', (e) => {
    e.stopPropagation();
    const panel = $('#appearance');
    if (panel) panel.hidden = !panel.hidden;
  });
  $('#appearance')?.addEventListener('click', (e) => {
    const s = e.target.closest('[data-accent]');
    if (s) setAccent(s.dataset.accent);
  });
  $('#compact-toggle')?.addEventListener('change', (e) => saveLook({ compact: e.target.checked }));
  $('#motion-toggle')?.addEventListener('change', (e) => saveLook({ motion: e.target.checked }));
  document.addEventListener('click', (e) => {
    if (!e.target.closest('#appearance') && !e.target.closest('#appearance-btn')) {
      const panel = $('#appearance');
      if (panel) panel.hidden = true;
    }
  });
  document.addEventListener('keydown', (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      const el = $('#cmdk');
      if (el && !el.hidden) closePalette(); else openPalette();
      return;
    }
    const el = $('#cmdk');
    if (!el || el.hidden) return;
    if (e.key === 'Escape') { e.preventDefault(); closePalette(); }
    else if (e.key === 'ArrowDown') {
      e.preventDefault();
      paletteIndex = Math.min(paletteItems.length - 1, paletteIndex + 1);
      paintPalette($('#cmdk-input')?.value || '');
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      paletteIndex = Math.max(0, paletteIndex - 1);
      paintPalette($('#cmdk-input')?.value || '');
    } else if (e.key === 'Enter') {
      e.preventDefault();
      runPalette(paletteIndex);
    } else if (e.key === 'Tab') {
      const focusable = [...el.querySelectorAll('button:not([disabled]), input:not([disabled])')]
        .filter((node) => node.offsetParent !== null);
      if (!focusable.length) return;
      const first = focusable[0], last = focusable[focusable.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault(); last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault(); first.focus();
      }
    }
  });
}

loadAppearance();
bindChrome();

$$('nav button').forEach((b) => b.addEventListener('click', () => switchTab(b.dataset.tab)));

// Cross-tab links ("Open Setup", "Read from screen") live in rendered HTML, so
// one delegated listener owns them instead of every binder repeating it.
document.addEventListener('click', (e) => {
  const go = e.target.closest('[data-goto]');
  if (go) switchTab(go.dataset.goto);
});

// 1–9 switch tabs. Ignored while typing, so a quest target of 4 is still a 4.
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
