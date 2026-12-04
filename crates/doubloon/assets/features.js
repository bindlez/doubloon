'use strict';

/* The relaunch surface: Overview, History and Replay Studio.
   Loaded before app.js so the router can find these modules on first paint. */

/* ------------------------------------------------------------------ helpers */

function localizedDate(unix) {
  return new Date(unix * 1000).toLocaleDateString([], {
    weekday: 'short', month: 'short', day: 'numeric',
  });
}

function shortDate(unix) {
  return new Date(unix * 1000).toLocaleDateString([], { month: 'short', day: 'numeric' });
}

function goalBar(value, goal, label, tone = '') {
  const pct = goal > 0 ? Math.min(100, (value / goal) * 100) : 0;
  const left = Math.max(0, goal - value);
  return `<div class="goal-line ${tone}">
    <div class="goal-top"><span>${esc(label)}</span><b>${fmt(value)}<small> / ${fmt(goal)}</small></b></div>
    <div class="goal-track"><i style="width:${pct.toFixed(1)}%"></i></div>
    <div class="goal-foot">${value >= goal ? 'Cleared — everything from here is surplus.' : `${fmt(left)} to go`}</div>
  </div>`;
}

function overviewAchievements() {
  const t = state.totals || {};
  const ins = state.insights || {};
  const set = state.set || { owned: 0 };
  const passes = state.passes || [];
  const quests = state.quests || {};
  const hours = ins.hours || new Array(24).fill(0);
  const night = hours.slice(0, 5).reduce((a, b) => a + b, 0);
  const donePass = passes.some((p) => p.target > 0 && p.level >= p.target);
  return [
    { icon: '✦', title: 'First light', desc: 'Open your first chest', got: (t.chests || 0) >= 1 },
    { icon: '◈', title: 'Double digits', desc: 'Reach 10 chests', got: (t.chests || 0) >= 10 },
    { icon: '▤', title: 'Century', desc: 'Reach 100 chests', got: (t.chests || 0) >= 100 },
    { icon: '✧', title: 'Four figures', desc: 'Reach 1,000 chests', got: (t.chests || 0) >= 1000 },
    { icon: '↺', title: 'Long game', desc: 'Keep a 7-day streak', got: (ins.longest_streak || 0) >= 7 },
    { icon: '⚡', title: 'Hot hand', desc: 'Open 10 chests in a row', got: (ins.best_streak || 0) >= 10 },
    { icon: '▦', title: 'Curator', desc: 'Collect 10 set treasures', got: (set.owned || 0) >= 10 },
    { icon: '◉', title: 'Sprite run', desc: 'Open 25 sprite chests', got: (t.sprite || 0) >= 25 },
    { icon: '◇', title: 'Quest line', desc: 'Complete 10 tracked quests', got: (quests.done || 0) >= 10 },
    { icon: '▥', title: 'Track record', desc: 'Finish a season pass', got: donePass },
    { icon: '⤓', title: 'Correction', desc: 'Import 10 replay chests', got: (t.replay_source || t.replay || 0) >= 10 },
    { icon: '☾', title: 'Night shift', desc: 'Open 50 chests before 05:00', got: night >= 50 },
  ];
}

function overviewHeatmap() {
  const ins = state.insights || {};
  const counts = ins.calendar || [];
  if (!counts.length) return '<p class="note">The calendar fills in as the ledger grows.</p>';
  const max = Math.max(1, ...counts);
  const cells = counts.map((n, i) => {
    const at = (state.now || Math.floor(Date.now() / 1000)) - (counts.length - 1 - i) * 86400;
    const d = new Date(at * 1000);
    const level = n === 0 ? 0 : n <= max * 0.12 ? 1 : n <= max * 0.3 ? 2 : n <= max * 0.6 ? 3 : 4;
    return `<span class="heat-cell l${level}" title="${esc(d.toLocaleDateString([], { weekday: 'long', month: 'long', day: 'numeric' }))} · ${fmt(n)} chest${n === 1 ? '' : 's'}"></span>`;
  }).join('');
  return `<div class="heat-wrap">
    <div class="heat-grid" role="img" aria-label="Chests per day, last twelve weeks">${cells}</div>
    <div class="heat-legend"><span>less</span><i class="heat-cell l0"></i><i class="heat-cell l1"></i><i class="heat-cell l2"></i><i class="heat-cell l3"></i><i class="heat-cell l4"></i><span>more</span></div>
  </div>`;
}

function tokenOrbit() {
  const odds = state.odds || {};
  const chance = Math.max(0, Math.min(1, odds.chance || 0));
  const R = 58, C = 2 * Math.PI * R;
  const len = chance * C;
  const pctText = chance <= 0 ? '0%' : chance < 0.0001 ? '<0.01%' : `${(chance * 100).toFixed(chance < 0.01 ? 3 : 2)}%`;
  return `<div class="orbit">
    <svg viewBox="0 0 160 160" role="img" aria-label="Chance of at least one token so far">
      <circle class="orbit-track" cx="80" cy="80" r="${R}"></circle>
      <circle class="orbit-value" cx="80" cy="80" r="${R}" transform="rotate(-90 80 80)" stroke-dasharray="${len.toFixed(2)} ${(C - len).toFixed(2)}"></circle>
      <circle class="orbit-dot" cx="${(80 + R * Math.cos(-Math.PI / 2 + chance * Math.PI * 2)).toFixed(1)}" cy="${(80 + R * Math.sin(-Math.PI / 2 + chance * Math.PI * 2)).toFixed(1)}" r="3"></circle>
    </svg>
    <div class="orbit-label"><b>${pctText}</b><span>token chance</span><small>${odds.owned ? 'owned' : odds.window || 'base odds'}</small></div>
  </div>`;
}

function renderOverview() {
  if (!state) return '';
  const t = state.totals || {};
  const ins = state.insights || {};
  const cfg = state.config || {};
  const dailyGoal = Math.max(1, Number(cfg.daily_goal) || 10);
  const weeklyGoal = Math.max(1, Number(cfg.weekly_goal) || 50);
  const today = ins.today || 0;
  const week = ins.week || 0;
  const total = t.chests || 0;
  const set = state.set || { owned: 0, total: 25, tiers: [], items: [] };
  const passes = state.passes || [];
  const achievements = overviewAchievements();
  const earned = achievements.filter((a) => a.got).length;
  const streak = ins.streak_days || 0;
  const sessions = state.sessions || [];
  const live = state.live || {};
  const recent = (live.recent || []).slice(0, 6);
  const firstRun = !total && !(set.owned || 0) && live.status === 'idle';
  const goalPct = dailyGoal ? Math.min(100, (today / dailyGoal) * 100) : 0;

  const onboarding = firstRun ? `
    <div class="first-run">
      <div class="first-copy"><span class="kicker">First expedition</span>
        <h2>Three steps, then the ledger starts.</h2>
        <p>Calibrate once around a <b>+XP CHEST</b> toast, play a match, and let the dashboard keep the record.
        The default region works for the recorded HUD, but a verified calibration is the trustworthy path.</p>
      </div>
      <div class="first-steps">
        <div><b>01</b><span>Calibrate the pop-up</span></div>
        <div><b>02</b><span>Open one chest</span></div>
        <div><b>03</b><span>Read the room</span></div>
      </div>
      <div class="row-actions"><button class="action" data-goto="setup">Open Setup</button>
      <button class="action ghost" data-goto="scan">Try the scanner</button></div>
    </div>` : '';

  const passRows = passes.map((p) => {
    const pct = p.target ? Math.min(100, (p.level / p.target) * 100) : 0;
    return `<div class="radar-row"><div><b>${esc(p.label)}</b><small>${fmt(p.left)} ${esc(p.noun)}${p.left === 1 ? '' : 's'} left</small></div>
      <div class="radar-track"><i style="width:${pct.toFixed(1)}%"></i></div><span>${fmt(p.level)}/${fmt(p.target)}</span></div>`;
  }).join('') || '<p class="note">No pass tracks configured yet.</p>';

  const sessionRows = sessions.slice(0, 4).map((s) => {
    const when = localizedDate(s.first);
    return `<div class="session-row"><div><b>${fmt(s.chests)} chests</b><small>${esc(when)}</small></div>
      <span>${s.minutes ? fmt(s.minutes) + 'm' : '<1m'}</span><span>${s.per_hour ? fmt(s.per_hour, 0) + '/h' : '—'}</span>
      <button class="mini-link" data-goto="history">open</button></div>`;
  }).join('') || '<p class="note">The first match starts a session.</p>';

  return `
    ${onboarding}
    <div class="mission-hero">
      <div class="mission-copy">
        <div class="kicker">Battle royale ledger · ${esc(state.season.label)}</div>
        <h2 class="display">${fmt(total)}<small> chests</small></h2>
        <p class="lede">${total ? `${fmt(today)} today · ${fmt(week)} this week · ${fmt(streak)} day streak` : 'The ledger is waiting for its first chest.'}</p>
        <div class="hero-actions">
          <button class="action" data-quick="chest">+ Chest</button>
          <button class="action ghost" data-quick="sprite">+ Sprite</button>
          <button class="action ghost" data-quick="calibrate">Calibrate</button>
          <button class="action ghost" data-goto="replay">Import replay</button>
        </div>
        <div class="hero-chips">
          <span><b>${fmt(ins.best_streak || 0)}</b> best run</span>
          <span><b>${fmt(set.owned || 0)}/${fmt(set.total || 25)}</b> set</span>
          <span><b>${fmt(state.odds.chests_to_50 || 0)}</b> to token 50%</span>
        </div>
      </div>
      <div class="mission-orbit">
        ${tokenOrbit()}
        <div class="orbit-foot">${state.odds.owned ? 'The token is in the ledger.' : `Next token window: <b>${esc(state.odds.window || 'base rates')}</b>`}</div>
      </div>
    </div>

    <div class="overview-grid">
      <section class="panel goals-panel">
        <div class="panel-head"><div><span class="kicker">Today</span><h2>Keep the pace</h2></div>
          <button class="mini-link" data-goto="setup">edit goals</button></div>
        ${goalBar(today, dailyGoal, 'Daily chests', today >= dailyGoal ? 'cleared' : '')}
        ${goalBar(week, weeklyGoal, 'Rolling week', week >= weeklyGoal ? 'cleared' : '')}
        <div class="goal-next"><span>Next milestone</span><b>${ins.milestone_next ? fmt(ins.milestone_next) + ' chests' : 'every milestone cleared'}</b>
          <div class="goal-track"><i style="width:${ins.milestone_next ? ((total / ins.milestone_next) * 100).toFixed(1) : 100}%"></i></div></div>
        <p class="note">${goalPct >= 100 ? 'Daily target cleared. Bank the rest if you want.' : `${fmt(Math.max(0, dailyGoal - today))} chests to today’s target.`}</p>
      </section>

      <section class="panel radar-panel">
        <div class="panel-head"><div><span class="kicker">Season radar</span><h2>Three tracks, one pool</h2></div><span class="count-badge">${fmt(passes.length)} tracks</span></div>
        <div class="radar-list">${passRows}</div>
        <div class="radar-split"><div><b>${fmt(set.owned || 0)}</b><span>treasures</span></div>
          <div><b>${fmt(state.quests.open || 0)}</b><span>quests open</span></div>
          <div><b>${fmt(ins.active_days || 0)}</b><span>active days</span></div></div>
      </section>

      <section class="panel achievements-panel">
        <div class="panel-head"><div><span class="kicker">Milestones</span><h2>Field achievements</h2></div><span class="count-badge">${earned}/${achievements.length}</span></div>
        <div class="achievement-grid">
          ${achievements.map((a) => `<div class="achievement ${a.got ? 'got' : ''}" title="${esc(a.desc)}">
            <span class="ach-ico">${a.icon}</span><div><b>${esc(a.title)}</b><small>${esc(a.desc)}</small></div>
            ${a.got ? '<em>earned</em>' : '<em>locked</em>'}</div>`).join('')}
        </div>
      </section>

      <section class="panel heat-panel">
        <div class="panel-head"><div><span class="kicker">Last 12 weeks</span><h2>The shape of the hunt</h2></div>
          <span class="count-badge">${fmt(ins.active_days || 0)} active</span></div>
        ${overviewHeatmap()}
        <div class="heat-stats"><span><b>${fmt(ins.best_week || 0)}</b> best week</span><span><b>${fmt(ins.week_prev || 0)}</b> previous 7 days</span><span><b>${fmt(ins.longest_streak || 0)}</b> longest streak</span></div>
      </section>

      <section class="panel sessions-panel">
        <div class="panel-head"><div><span class="kicker">Recently</span><h2>Runs</h2></div><button class="mini-link" data-goto="history">view journal</button></div>
        <div class="session-list">${sessionRows}</div>
      </section>

      <section class="panel activity-panel">
        <div class="panel-head"><div><span class="kicker">Live pipeline</span><h2>What the reader saw</h2></div><span class="status ${esc(live.status)}"><span class="dot"></span>${esc(live.status)}</span></div>
        <div class="activity-list">${recent.length ? recent.map((e) => `<div class="activity-row"><span class="activity-time">${new Date(e.at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}</span><span class="activity-kind ${esc(e.kind)}">${esc(e.kind)}</span><span>${esc(e.detail || '—')}</span></div>`).join('') : '<p class="note">No read yet. Start a match or add a chest by hand.</p>'}</div>
        <div class="activity-foot"><span>${fmt(live.captures || 0)} captures</span><span>${fmt(live.ocr_runs || 0)} OCR runs</span><span>${live.window ? esc(live.window) : 'no game window'}</span></div>
      </section>
    </div>

    <div class="overview-bottom">
      <section class="panel records-panel">
        <div class="panel-head"><div><span class="kicker">Personal records</span><h2>The numbers worth keeping</h2></div></div>
        <div class="record-grid">
          <div><span>Best day</span><b>${ins.best_day ? fmt(ins.best_day.chests) : '—'}</b><small>${ins.best_day ? shortDate(ins.best_day.at) : 'not yet'}</small></div>
          <div><span>Best run</span><b>${fmt(ins.best_streak || 0)}</b><small>chests in a row</small></div>
          <div><span>Longest streak</span><b>${fmt(ins.longest_streak || 0)}</b><small>days</small></div>
          <div><span>Collection</span><b>${fmt(set.owned || 0)}</b><small>of ${fmt(set.total || 25)}</small></div>
        </div>
        <p class="note">Comparison is a mirror, not a scoreboard. The ledger only knows what it was shown.</p>
      </section>
      <section class="panel next-panel">
        <span class="kicker">Continue</span>
        <h2>Your next move</h2>
        <div class="next-links">
          <button data-goto="plan"><b>Captain's Table</b><span>What to do next, and what it is actually worth</span><em>→</em></button>
          <button data-goto="history"><b>History journal</b><span>Filter every read by mode, kind and source</span><em>→</em></button>
          <button data-goto="insights"><b>Insights</b><span>See your hour profile and chest mix</span><em>→</em></button>
          <button data-goto="odds"><b>Odds lab</b><span>Project the next N chests</span><em>→</em></button>
          <button data-goto="setup"><b>Instrumentation</b><span>Calibration, capture and goals</span><em>→</em></button>
        </div>
      </section>
    </div>`;
}

function bindOverview() {
  const root = $('#overview');
  if (!root) return;
  root.onclick = async (e) => {
    const q = e.target.closest('[data-quick]');
    if (!q) return;
    const action = q.dataset.quick;
    if (action === 'chest') addChest('normal');
    else if (action === 'sprite') addChest('sprite');
    else if (action === 'calibrate') startCalibration();
  };
}

/* ------------------------------------------------------------------ history */

const historyState = {
  filters: { mode: 'all', kind: 'all', source: 'all', q: '' },
  rows: [],
  total: 0,
  offset: 0,
  limit: 80,
  loading: false,
  sources: null,
};
// Filters and "load more" can overlap. Only the newest request may paint the
// journal, otherwise a slow older filter can overwrite the rows the selector
// now claims to show.
let historyRequest = 0;

function historyQuery(limit = historyState.limit, offset = historyState.offset) {
  const f = historyState.filters;
  const params = new URLSearchParams({
    limit: String(limit), offset: String(offset),
    mode: f.mode, kind: f.kind, source: f.source, q: f.q,
  });
  return `/api/history?${params.toString()}`;
}

function historyWhen(e) {
  if (e.replay_clock) {
    const s = Math.max(0, Math.round(e.opened_at));
    return `+${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
  }
  return new Date(e.opened_at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

function renderHistoryRows() {
  const rows = historyState.rows;
  if (historyState.loading && !rows.length) return '<div class="journal-empty"><span class="spinner"></span>Reading the ledger…</div>';
  if (!rows.length) return `<div class="journal-empty"><b>No rows match.</b><span>Try clearing the filters, or open a chest in game.</span></div>`;
  let group = '';
  const body = rows.map((e) => {
    const key = e.replay_clock ? 'Replay matches' : new Date(e.opened_at * 1000).toLocaleDateString([], { weekday: 'long', month: 'short', day: 'numeric' });
    let head = '';
    if (key !== group) {
      group = key;
      head = `<div class="journal-day"><span>${esc(key)}</span><i></i></div>`;
    }
    const kind = e.kind === 'rare' ? 'rare' : e.kind === 'sprite' ? 'sprite' : e.kind === 'unknown' ? 'unknown' : 'normal';
    return `${head}<div class="journal-row">
      <span class="journal-time">${esc(historyWhen(e))}</span>
      <span class="journal-kind ${kind}">${esc(e.kind_label || e.kind)}</span>
      <span class="journal-mode">${esc(e.mode)}${e.disposition === 'broken' ? ' · broken' : ''}${e.team ? ' · team observed' : ''}</span>
      <span class="journal-source ${esc(e.source)}">${esc(e.source)}</span>
      <span class="journal-id" title="${esc(e.match_id)}">${esc(e.match_id)}</span>
      <span class="journal-conf">${fmt((e.confidence || 0) * 100)}%</span>
    </div>`;
  }).join('');
  return `${body}
    <div class="journal-foot"><span>${fmt(rows.length)} of ${fmt(historyState.total)} rows</span>
      ${rows.length < historyState.total ? '<button class="action ghost" id="h-more">Load more</button>' : '<span class="note">End of the journal</span>'}
    </div>`;
}

function paintHistory() {
  const box = $('#h-journal');
  if (box) box.innerHTML = renderHistoryRows();
  const count = $('#h-count');
  if (count) count.textContent = `${fmt(historyState.total)} row${historyState.total === 1 ? '' : 's'}`;
}

function paintHistorySources() {
  const s = historyState.sources;
  if (!s) return;
  const replay = $('#h-source-replay');
  const note = $('#h-source-note');
  if (replay) replay.textContent = fmt(s.personal_replay ?? s.replay ?? 0);
  if (note) note.textContent = `${fmt(s.ocr || 0)} live OCR · ${fmt(s.manual || 0)} manual`;
}

function historySessionCards(sessions) {
  return sessions.length ? `<div class="history-session-grid" id="h-session-cards">${sessions.map((s) => `<div class="history-session">
    <div><b>${fmt(s.chests)} chests</b><span>${esc(localizedDate(s.first))}</span></div>
    <div><em>${s.minutes ? fmt(s.minutes) + 'm' : '<1m'}</em><span>${s.per_hour ? fmt(s.per_hour, 0) + '/h' : 'rate pending'}</span></div>
    <small>${esc(s.match_id)}</small></div>`).join('')}</div>`
    : '<p class="note" id="h-session-cards">No sessions yet. A chest with a wall clock starts one.</p>';
}

function paintHistorySummary() {
  const t = state.totals || {};
  const rate = state.rate || {};
  const sessions = state.sessions || [];
  const set = (id, value) => { const el = document.getElementById(id); if (el) el.textContent = value; };
  set('h-stat-sessions', fmt(t.matches || 0));
  set('h-stat-rate', rate.per_hour ? fmt(rate.per_hour, 0) : '—');
  set('h-stat-rate-note', rate.confident ? 'chests / hour' : 'needs more data');
  set('h-stat-week', fmt(state.insights?.week || 0));
  set('h-session-count', `latest ${fmt(sessions.length)}`);
  const cards = $('#h-session-cards');
  if (cards) cards.outerHTML = historySessionCards(sessions);
  paintHistorySources();
}

async function fetchHistory(reset = false) {
  if (historyState.loading && !reset) return;
  const request = ++historyRequest;
  if (reset) {
    historyState.offset = 0;
    historyState.rows = [];
  }
  historyState.loading = true;
  paintHistory();
  try {
    const res = await fetch(api(historyQuery()), { cache: 'no-store' });
    const data = await res.json();
    if (request !== historyRequest) return;
    if (!res.ok || data.ok === false) throw new Error(data.error || `HTTP ${res.status}`);
    historyState.rows = reset ? data.events : historyState.rows.concat(data.events);
    historyState.total = data.total;
    historyState.offset = data.offset + data.events.length;
    if (data.sources) historyState.sources = data.sources;
    paintHistory();
    paintHistorySources();
  } catch (e) {
    if (request !== historyRequest) return;
    const box = $('#h-journal');
    if (box) box.innerHTML = `<div class="journal-empty error"><b>Could not read the journal.</b><span>${esc(e.message)}</span></div>`;
  } finally {
    if (request === historyRequest) historyState.loading = false;
  }
}

// A revision changed while History is open. Fetch the same number of rows the
// player already has instead of resetting to page one, then repaint the page's
// metrics and sessions from the new state. Filters and loaded pages survive.
async function pollHistory() {
  if (historyState.loading) return;
  const request = ++historyRequest;
  const limit = Math.min(300, Math.max(historyState.limit, historyState.rows.length));
  try {
    const res = await fetch(api(historyQuery(limit, 0)), { cache: 'no-store' });
    const data = await res.json();
    if (request !== historyRequest) return;
    if (!res.ok || data.ok === false) return;
    historyState.rows = data.events;
    historyState.total = data.total;
    historyState.offset = data.events.length;
    if (data.sources) historyState.sources = data.sources;
    const y = window.scrollY;
    paintHistory();
    paintHistorySummary();
    window.scrollTo(0, y);
  } catch (e) {
    // Keep the last good journal; the next poll or filter change retries.
  }
}

function readHistoryFilters() {
  const mode = $('#h-mode')?.value || 'all';
  const kind = $('#h-kind')?.value || 'all';
  const source = $('#h-source')?.value || 'all';
  const q = ($('#h-q')?.value || '').trim();
  historyState.filters = { mode, kind, source, q };
}

function renderHistory() {
  const t = state.totals || {};
  const sessions = state.sessions || [];
  const rate = state.rate || {};
  return `
    <div class="section-head"><div><span class="kicker">The record</span><h2>Every read, accounted for</h2>
      <p class="note">Live toasts, hand corrections and replay rows live together here. Replay rows carry a match-relative clock and are marked; the journal is the authoritative view, so a match a replay has described is not double-counted.</p></div>
      <a class="action ghost" href="${api('/api/export?format=csv')}" download>Export CSV</a></div>

    <div class="history-stats">
      <div class="metric"><span>Sessions</span><b id="h-stat-sessions">${fmt(t.matches || 0)}</b><small>live matches</small></div>
      <div class="metric"><span>Average rate</span><b id="h-stat-rate">${rate.per_hour ? fmt(rate.per_hour, 0) : '—'}</b><small id="h-stat-rate-note">${rate.confident ? 'chests / hour' : 'needs more data'}</small></div>
      <div class="metric"><span>Last 7 days</span><b id="h-stat-week">${fmt(state.insights.week || 0)}</b><small>chests</small></div>
      <div class="metric"><span>Personal replay rows</span><b id="h-source-replay">${fmt(t.replay_source || t.replay || 0)}</b><small id="h-source-note">${fmt(t.ocr || 0)} live OCR · ${fmt(t.manual || 0)} manual</small></div>
    </div>

    <div class="panel journal-panel">
      <div class="journal-tools">
        <label class="field compact-field"><span>Mode</span><select id="h-mode">
          <option value="all">All modes</option><option value="br">Battle royale</option><option value="reload">Reload</option><option value="blitz">Blitz</option>
        </select></label>
        <label class="field compact-field"><span>Kind</span><select id="h-kind">
          <option value="all">All chests</option><option value="normal">Normal</option><option value="rare">Rare</option><option value="sprite">Sprite</option><option value="unknown">Unclassified</option>
        </select></label>
        <label class="field compact-field"><span>Source</span><select id="h-source">
          <option value="all">Any source</option><option value="ocr">Live OCR</option><option value="manual">Manual</option><option value="replay">Replay</option>
        </select></label>
        <label class="field search-field"><span>Search</span><input id="h-q" type="search" placeholder="match or container id" autocomplete="off"></label>
      </div>
      <div class="journal-head"><span>Time</span><span>Container</span><span>Mode</span><span>Source</span><span>Match</span><span>Conf.</span></div>
      <div id="h-journal" class="journal"><div class="journal-empty"><span class="spinner"></span>Reading the ledger…</div></div>
      <div class="journal-meta"><span id="h-count">—</span><span class="note">Live rows newest first · replay rows keep their match clock · times are local</span></div>
    </div>

    <div class="panel sessions-history">
      <div class="panel-head"><div><span class="kicker">Grouped by match</span><h2>Recent sessions</h2></div><span class="count-badge" id="h-session-count">latest ${fmt(sessions.length)}</span></div>
      ${historySessionCards(sessions)}
    </div>`;
}

function bindHistory() {
  const root = $('#history');
  if (!root) return;
  readHistoryFilters();
  const mode = $('#h-mode'), kind = $('#h-kind'), source = $('#h-source'), q = $('#h-q');
  if (mode) mode.value = historyState.filters.mode;
  if (kind) kind.value = historyState.filters.kind;
  if (source) source.value = historyState.filters.source;
  if (q) q.value = historyState.filters.q;
  const changed = () => { readHistoryFilters(); fetchHistory(true); };
  mode?.addEventListener('change', changed);
  kind?.addEventListener('change', changed);
  source?.addEventListener('change', changed);
  let timer = null;
  q?.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(changed, 220); });
  root.onclick = (e) => {
    if (e.target.closest('#h-more')) {
      fetchHistory(false);
    }
  };
  fetchHistory(true);
}

window.DoubloonHistory = { render: renderHistory, bind: bindHistory, refresh: () => fetchHistory(true), poll: pollHistory };

/* ------------------------------------------------------------------- replay */

function replayReport(r) {
  const report = r.report || {};
  const s = r.summary || {};
  const mode = r.dry_run ? 'Dry run — nothing was written.' : r.applied ? `${fmt(r.applied)} record(s) written.` : 'Nothing changed.';
  return `<div class="replay-result ${r.dry_run ? 'dry' : 'live'}">
    <div class="replay-result-head"><div><span class="kicker">${r.dry_run ? 'Preview' : 'Imported'}</span><h2>${esc(r.match_id)}</h2></div>
      <span class="count-badge">${esc(r.game_mode)}</span></div>
    <div class="replay-kpis">
      <div><b>${fmt(s.chests || 0)}</b><span>observed chests</span></div>
      <div><b>${fmt(s.personal ?? s.chests ?? 0)}</b><span>personal</span></div>
      <div><b>${fmt(s.normal || 0)} / ${fmt(s.rare || 0)} / ${fmt(s.sprite || 0)}</b><span>normal / rare / sprite</span></div>
      <div><b>${fmt(s.broken || 0)}</b><span>broken</span></div>
      ${s.team ? `<div><b>${fmt(s.team)}</b><span>team observed (match)</span></div>` : ''}
      ${s.unattributed ? `<div><b>${fmt(s.unattributed)}</b><span>unattributed</span></div>` : ''}
      <div><b>${fmt(s.per_hour || 0, 0)}</b><span>personal / hour</span></div>
    </div>
    <div class="replay-report">
      <div><span>Live rows covered</span><b>${fmt(report.live_rows || 0)}</b></div>
      <div><span>Matched to replay</span><b>${fmt(report.matched || 0)}</b></div>
      <div><span>Replay-only</span><b>${fmt(report.replay_only || 0)}</b></div>
      ${report.team_only ? `<div><span>Team-only</span><b>${fmt(report.team_only)}</b></div>` : ''}
      ${report.unattributed_only ? `<div><span>Unattributed only</span><b>${fmt(report.unattributed_only)}</b></div>` : ''}
      ${report.replace_replay ? `<div><span>Replaced replay rows</span><b>${fmt(report.current_replay || 0)}</b></div>` : ''}
      <div><span>Live-only</span><b>${fmt(report.live_only || 0)}</b></div>
      <div><span>Match id</span><b>${report.named ? 'named by transcript' : report.live_rows ? 'matched by clock' : 'no live match'}</b></div>
      <div><span>Window</span><b>${report.live_rows === 0 ? 'no live rows' : report.window_overlap === false ? 'no overlap — check the clock' : 'overlaps'}</b></div>
    </div>
    <p class="note">${esc(mode)} ${report.live_matches?.length ? `Superseded: ${esc(report.live_matches.join(', '))}.` : 'No live match was replaced.'}</p>
    ${s.team && !s.team_goal ? '<p class="note">Team rows are shown for the whole match here; the Session card counts battle-royale goal rows only.</p>' : ''}
    ${r.forced ? '<p class="warn">Imported with the force override. Check the transcript before trusting it.</p>' : ''}
  </div>`;
}

function renderReplay() {
  const replayTotal = state.totals?.replay_source || 0;
  return `
    <div class="section-head"><div><span class="kicker">Match import</span><h2>Let the replay settle the match</h2>
      <p class="note">A live toast can be missed or double-read. A finished transcript is the record. Import one here and every live row for that match is replaced in one synced write — the same rules as the CLI, now in the dashboard.</p></div>
      <span class="count-badge">${fmt(replayTotal)} personal replay chests</span></div>

    <div class="replay-layout">
      <section class="panel replay-form">
        <div class="panel-head"><div><span class="kicker">Import</span><h2>One transcript</h2></div></div>
        <label class="field"><span>Transcript file</span><input id="r-file" type="file" accept=".json,application/json"></label>
        <label class="field"><span>or paste JSON</span><textarea id="r-text" rows="12" spellcheck="false" placeholder='{"version":1,"match_id":"…","started_at":1796253292,"duration":1112.5,"complete":true,"chests":[…]}'></textarea></label>
        <div class="replay-options">
          <label class="field"><span>Live match id (optional)</span><input id="r-live" type="text" placeholder="live-2026-12-02T19:14:52Z"></label>
          <label class="pop-check"><input type="checkbox" id="r-force"> I checked an incomplete transcript (force)</label>
        </div>
        <div class="row-actions">
          <button class="action ghost" id="r-dry">Preview dry run</button>
          <button class="action" id="r-import">Import replay</button>
          <span class="note" id="r-file-note" style="align-self:center">Nothing is written until you import.</span>
        </div>
        <div id="r-out" class="replay-out"></div>
      </section>

      <aside class="replay-aside">
        <div class="panel">
          <span class="kicker">What it changes</span>
          <h2>Truth, not a second count</h2>
          <p class="note">The importer matches the replay's clock to live rows, marks the match superseded, then writes the replay rows. A second import of the same file dedupes; the ledger never counts both.</p>
          <div class="replay-rules">
            <div><b>01</b><span>A transcript that never claimed to finish is refused unless you force it.</span></div>
            <div><b>02</b><span>An empty replay that would delete live chests is refused.</span></div>
            <div><b>03</b><span>Mode comes from the transcript: Reload and Blitz stay out of the BR goal.</span></div>
          </div>
        </div>
        <div class="panel">
          <span class="kicker">Format</span>
          <h2>Producer contract</h2>
          <p class="note">Doubloon does not decode Epic's replay container. A producer turns the replay into this small JSON shape; the source is optional, the completeness claim is not.</p>
          <pre class="code-sample">{
  "version": 1,
  "match_id": "replay-…",
  "started_at": 1796253292,
  "duration": 1112.5,
  "game_mode": "br",
  "complete": true,
  "chests": [
    { "time": 42.5, "actor": "Tiered_Chest_Athena_12" }
  ]
}</pre>
        </div>
      </aside>
    </div>`;
}

function bindReplay() {
  const root = $('#replay');
  if (!root) return;
  const text = $('#r-text');
  const out = $('#r-out');
  const note = $('#r-file-note');
  const file = $('#r-file');
  file?.addEventListener('change', async () => {
    const f = file.files?.[0];
    if (!f) return;
    try {
      const body = await f.text();
      text.value = body;
      if (note) note.textContent = `${f.name} · ${(f.size / 1024).toFixed(1)} KB loaded`;
    } catch (e) {
      if (note) note.textContent = e.message;
      toast('Could not read that file.', true);
    }
  });

  const run = async (dry) => {
    const raw = (text?.value || '').trim();
    if (!raw) { toast('Paste a transcript or choose a file first.', true); return; }
    if (raw.length > 2 * 1024 * 1024) {
      if (out) out.innerHTML = '<div class="journal-empty error"><b>That transcript is larger than 2 MB.</b><span>Trim it or split the match into smaller files.</span></div>';
      return;
    }
    let transcript;
    try { transcript = JSON.parse(raw); } catch (e) {
      if (out) out.innerHTML = `<div class="journal-empty error"><b>That is not JSON.</b><span>${esc(e.message)}</span></div>`;
      return;
    }
    const buttons = [$('#r-dry'), $('#r-import')];
    buttons.forEach((b) => { if (b) b.disabled = true; });
    if (out) out.innerHTML = '<div class="journal-empty"><span class="spinner"></span>Reconciling…</div>';
    try {
      const body = { transcript, dry_run: dry, force: !!$('#r-force')?.checked, live_match_id: ($('#r-live')?.value || '').trim() || null };
      // The server's limit is on the serialized request, not just the pasted
      // text; account for the wrapper before sending an almost-2 MB document.
      if (new TextEncoder().encode(JSON.stringify(body)).length > 2 * 1024 * 1024) {
        if (out) out.innerHTML = '<div class="journal-empty error"><b>That transcript is larger than 2 MB.</b><span>Trim it or split the match into smaller files.</span></div>';
        return;
      }
      const data = await post('/api/replay', body);
      if (out) out.innerHTML = replayReport(data);
      toast(dry ? 'Dry run complete — nothing written.' : `Replay imported · ${fmt(data.applied)} record(s).`);
      if (!dry) {
        state = await getState();
        renderHeader();
        // Keep the report on screen. A full replay-tab redraw would erase the
        // receipt the player just asked for; the header and next poll carry the
        // new totals.
        const badge = $('#replay .count-badge');
        if (badge) badge.textContent = `${fmt(state.totals.replay_source || 0)} personal replay chests`;
      }
    } catch (e) {
      if (out) out.innerHTML = `<div class="journal-empty error"><b>Import refused.</b><span>${esc(e.message)}</span></div>`;
      toast(e.message, true);
    } finally {
      buttons.forEach((b) => { if (b) b.disabled = false; });
    }
  };

  $('#r-dry')?.addEventListener('click', () => run(true));
  $('#r-import')?.addEventListener('click', () => run(false));
}

window.DoubloonReplay = { render: renderReplay, bind: bindReplay };
window.DoubloonOverview = { render: renderOverview, bind: bindOverview };

/* ------------------------------------------------------------ week review */

/* Rendered at the top of Insights by app.js. It is a pure function of the
   state the poll already carries; no extra request and no observer. */

function weekReviewHtml() {
  const totals = state.totals || {};
  const ins = state.insights || {};
  const week = Number(ins.week) || 0;
  const prev = Number(ins.week_prev) || 0;
  const total = Number(totals.chests) || 0;
  const sessions = Array.isArray(state.sessions) ? state.sessions : [];
  const team = Number(state.team && state.team.observed) || 0;
  const daily = Array.isArray(ins.daily) ? ins.daily : [];
  const activeWeek = daily.filter((n) => Number(n) > 0).length;
  const best = ins.best_day || null;
  const longest = Number(ins.longest_streak) || 0;
  const empty = !total && !week && !prev && !sessions.length && !team;

  if (empty) {
    return `<section class="panel week-review empty" aria-labelledby="week-review-title">
      <div class="week-review-head">
        <div><span class="kicker">Week in review</span><h2 id="week-review-title">No ledger yet</h2></div>
        <span class="count-badge">nothing measured</span>
      </div>
      <p class="note">This recap uses only chests already in the ledger. Open a chest, or import a replay,
      and the first honest week appears here.</p>
    </section>`;
  }

  let delta;
  if (!prev) {
    delta = week ? 'First active week in the record' : 'No chests in either window';
  } else {
    const change = week - prev;
    const percent = Math.round((Math.abs(change) / prev) * 100);
    delta = change === 0
      ? 'Even with the previous week'
      : `${change > 0 ? '+' : '−'}${fmt(Math.abs(change))} chests (${percent}%) vs the previous week`;
  }

  const sessionRows = sessions.slice(0, 3).map((s) => {
    const chests = Number(s.chests) || 0;
    const when = s.first ? localizedDate(s.first) : 'undated';
    const duration = s.minutes ? `${fmt(s.minutes)} min` : 'under a minute';
    const rate = s.per_hour ? `${fmt(s.per_hour, 0)}/h` : 'rate pending';
    return `<div class="week-session">
      <div><b>${fmt(chests)} ${chests === 1 ? 'chest' : 'chests'}</b><span>${esc(when)} · ${esc(duration)}</span></div>
      <em>${esc(rate)}</em>
    </div>`;
  }).join('');

  return `<section class="panel week-review" aria-labelledby="week-review-title">
    <div class="week-review-head">
      <div><span class="kicker">Week in review</span><h2 id="week-review-title">The record, not a forecast</h2>
        <p class="note">${esc(delta)}.</p></div>
      <span class="count-badge">${fmt(total)} personal chests</span>
    </div>
    <div class="week-review-grid">
      <div class="week-metric"><span>This week</span><b>${fmt(week)}</b><small>personal chests · last 7 days</small></div>
      <div class="week-metric"><span>Previous week</span><b>${fmt(prev)}</b><small>the seven days before that</small></div>
      <div class="week-metric"><span>Active days</span><b>${fmt(activeWeek)} / 7</b><small>days with at least one chest</small></div>
      <div class="week-metric"><span>Longest streak</span><b>${fmt(longest)}</b><small>${longest === 1 ? 'day' : 'days'} on record</small></div>
    </div>
    <div class="week-review-lower">
      <div class="week-highlight">
        <span class="kicker">Best day on record</span>
        <b>${best ? `${fmt(best.chests)} ${Number(best.chests) === 1 ? 'chest' : 'chests'}` : '—'}</b>
        <small>${best ? esc(shortDate(best.at)) : 'no day has a chest yet'}</small>
      </div>
      <div class="week-sessions">
        <div class="week-subhead"><span class="kicker">Recent sessions</span><span>${fmt(sessions.length)} in the journal</span></div>
        ${sessionRows || '<p class="note">No completed session yet. A chest with a wall clock starts one.</p>'}
      </div>
    </div>
    ${team ? `<p class="note week-team">Battle-royale team chests observed across the ledger: <b>${fmt(team)}</b> · a floor from replay evidence;
      it is all-time, not just this week, and is not included in any personal number above.</p>` : ''}
    <p class="note week-source">This review is derived from the ledger after every chest or replay import.
      It does not project the next week, and it does not count a teammate's chest as yours.</p>
  </section>`;
}
