'use strict';

/* The Captain's Table. The planner itself is `plan.rs` in doubloon-core; this
   file only draws it and runs one local "what if" calculation. Exposed as
   DoubloonPlan so app.js can resolve the tab without depending on load order. */

let planBudget = null;

const planP = () => (state && state.plan) || null;

function planWhen(unix) {
  if (!unix) return '—';
  return new Date(unix * 1000).toLocaleString([], {
    weekday: 'short', month: 'short', day: 'numeric',
    hour: 'numeric', minute: '2-digit',
  });
}

function planClock(at, end) {
  if (!at) return '';
  const now = state.now || 0;
  const text = end && now >= at && now < end
    ? `live · ${countdown(end - now)} left`
    : now >= at ? 'now' : countdown(at - now);
  return `<span class="tl-clock" data-plan-at="${at}" data-plan-end="${end || 0}">${text}</span>`;
}

function planKindLabel(kind) {
  return {
    event: 'Live event', login: 'Log in', drops: 'Twitch drops',
    deadline: 'Deadline', launch: 'Next season', window: 'Boosted rates',
    goal: 'Goal', pass: 'Pass', quest: 'Quest', habit: 'Habit', honest: 'The maths',
    activation: 'Token activation',
    pool: 'Pool open',
  }[kind] || kind;
}

function planCompact(n) {
  if (n >= 1e6) return (n / 1e6).toFixed(1).replace(/\.0$/, '') + 'M';
  if (n >= 1e4) return (n / 1e3).toFixed(0) + 'k';
  return fmt(n, 0);
}

function planTierRow(t) {
  const pips = Array.from({ length: t.total }, (_, i) =>
    `<i class="pip ${i < t.owned ? 'on' : ''}"></i>`).join('');
  const chance = t.closed ? '100%' : (t.chance === null || t.chance === undefined ? '—' : pct(t.chance));
  const expected = t.closed ? 'closed'
    : (t.expected_chests === null || t.expected_chests === undefined ? '—' : '~' + planCompact(t.expected_chests));
  // A lottery has no "at your pace": the hours would be a number with no plan
  // behind it. Show a dash rather than 4,303 days.
  const hoursLabel = t.hours === null || t.hours === undefined || t.reach !== 'reachable'
    ? '—' : hours(t.hours);
  const next = t.next_one_in ? `next 1 in ${fmt(t.next_one_in, 0)}` : 'nothing left';
  return `<div class="chart-row ${t.closed ? 'closed' : ''} ${t.chase ? 'chase' : ''}">
    <div class="chart-name"><b>${esc(t.label)}</b><span>${t.owned} of ${t.total} · ${next}</span>
      <div class="pips" aria-hidden="true">${pips}</div></div>
    <div class="chart-metric"><b>${expected}</b><span>chests to close</span></div>
    <div class="chart-metric"><b>${hoursLabel}</b><span>at your pace</span></div>
    <div class="chart-chance"><b>${chance}</b><span>before the close</span></div>
    <span class="badge ${esc(t.reach)}">${esc(t.verdict)}</span>
  </div>`;
}

function planMove(m, primary = false) {
  const clock = m.at ? ` ${planClock(m.at, m.end)}` : '';
  return `<div class="plan-primary ${primary ? 'lead' : ''}">
    <div class="plan-primary-top"><span class="plan-kind">${esc(planKindLabel(m.kind))}</span>${clock}</div>
    <h3>${esc(m.title)}</h3>
    <p>${esc(m.detail)}</p>
    <p class="plan-why">${esc(m.why)}</p>
    ${m.cta ? `<div class="row-actions"><button class="action ghost" data-goto="${esc(m.cta)}">${esc(m.cta_label || 'Open')}</button></div>` : ''}
  </div>`;
}

function planTimeline() {
  const p = planP();
  if (!p || !p.timeline || !p.timeline.length) {
    return '<p class="note">No dated events left in this schedule. Add the next season to schedule.json and the table fills again.</p>';
  }
  return `<div class="timeline-grid">${p.timeline.map((t) => {
    const endDate = t.end ? new Date(t.end * 1000) : null;
    const sameDay = endDate && new Date(t.at * 1000).toDateString() === endDate.toDateString();
    const when = t.end
      ? `${planWhen(t.at)} – ${sameDay ? endDate.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) : planWhen(t.end)}`
      : planWhen(t.at);
    // The schedule decides what pays out for attending (the finale does, the
    // doors opening does not), so the fact stays in the ledger, not this tab.
    const attend = t.attendable
      ? `<div class="row-actions"><button class="action ghost" data-attend="${esc(t.id)}" data-attended="${t.attended ? '1' : '0'}">${t.attended ? 'Attended ✓ — undo' : 'I was there'}</button></div>`
      : '';
    return `<div class="tl-card ${esc(t.kind)}">
      <div class="tl-top"><span class="plan-kind">${esc(planKindLabel(t.kind))}</span>${planClock(t.at, t.end)}</div>
      <div class="tl-label">${esc(t.label)}${t.confirmed ? '' : ' <span class="tl-unconfirmed">unconfirmed</span>'}</div>
      <div class="tl-whenline">${esc(when)}</div>
      <div class="tl-note">${esc(t.note)}</div>
      ${attend}
    </div>`;
  }).join('')}</div>`;
}

function planStamps() {
  const p = planP();
  const got = (p.badges || []).filter((b) => b.got).length;
  return `<div class="panel-head"><div><span class="kicker">Stamps</span><h2>${got} of ${(p.badges || []).length} earned</h2></div>
      <span class="count-badge">${fmt(p.boosted_chests || 0)} boosted chests</span></div>
    <div class="stamp-grid">${(p.badges || []).map((b) => `<div class="stamp ${b.got ? 'got' : ''}" title="${esc(b.desc)}">
      <div class="gl">${b.icon}</div><b>${esc(b.title)}</b><small>${esc(b.desc)}</small></div>`).join('')}</div>`;
}

function planActivationValue() {
  const el = document.getElementById('token-activation-date');
  if (!el || !el.value) return undefined;
  const [year, month, day] = el.value.split('-').map(Number);
  if (!year || !month || !day) return undefined;
  const selected = new Date(year, month - 1, day);
  const today = new Date();
  const missed = state.plan && state.plan.activation && state.plan.activation.status === 'missed';
  // Today means this click for a still-open window: the server defaults to its
  // own now. A missed window is always historical, even when the deadline
  // passed earlier today, so it must send local midnight instead.
  if (!missed && selected.toDateString() === today.toDateString()) return undefined;
  return Math.floor(selected.getTime() / 1000);
}

function planDateValue(unix) {
  const d = new Date(unix * 1000);
  const pad = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function planActivation(a) {
  if (!a) return '';
  const deadline = a.deadline ? planWhen(a.deadline) : 'the published deadline';
  const status = a.status === 'active' ? 'Open'
    : a.status === 'expired' ? 'Closed'
      : a.status === 'missed' ? 'Deadline missed' : 'Not activated';
  const expiry = a.expires_at ? planWhen(a.expires_at) : '';
  const left = a.days_left === null || a.days_left === undefined
    ? '' : `${fmt(a.days_left, 1)} days left`;
  const canRecord = a.status === 'unactivated' || a.status === 'missed';
  const lastRecordable = a.status === 'missed' && a.deadline ? a.deadline - 1 : Math.floor(Date.now() / 1000);
  const dateNote = a.status === 'missed'
    ? 'Historical dates are stored at local midnight, so the 14-day window is approximate.'
    : 'Today records the current time. A past date is stored at local midnight, so its 14-day window is approximate.';
  const control = canRecord
    ? `<label class="field"><span>${a.status === 'missed' ? 'Activation date (before the deadline)' : 'Activation date'}</span><input id="token-activation-date" type="date" value="${planDateValue(lastRecordable)}" max="${planDateValue(lastRecordable)}"></label>
       <p class="note" style="margin:-2px 0 8px;font-size:10px">${dateNote}</p>
       <div class="row-actions"><button class="action" data-token-activate="1">${a.status === 'missed' ? 'Record past activation' : 'I activated it'}</button></div>`
    : a.activated_at
      ? `<div class="row-actions"><button class="action ghost" data-token-activate="0">Undo activation</button></div>`
      : '';
  return `<div class="rank-card activation-card" style="border-color:color-mix(in srgb, var(--gold) 32%, var(--line))">
    <div class="plan-primary-top"><span class="plan-kind">Pirate Shop access</span><span class="tl-unconfirmed">${esc(status)}</span></div>
    <b style="display:block;font:600 16px/1.3 var(--display);margin:7px 0 5px">${a.status === 'active' ? 'The shop window is open' : a.status === 'unactivated' ? 'The token is waiting' : 'The first window is closed'}</b>
    <p class="note" style="margin:0 0 8px">${esc(a.note)}</p>
    ${a.status === 'active' ? `<div class="appointment-clock" style="font-size:18px">${left}</div><div class="appointment-when">Activated ${esc(planWhen(a.activated_at))} local · closes ${esc(expiry)} local</div>` : ''}
    ${a.status === 'expired' ? `<div class="appointment-when">Activated ${esc(planWhen(a.activated_at))} local · closed ${esc(expiry)} local</div>` : ''}
    ${a.status === 'unactivated' ? `<div class="appointment-when">Deadline ${esc(deadline)} local</div>` : ''}
    ${control}
    <p class="note" style="margin:8px 0 0;font-size:10px">${esc(a.second_window || '')}</p>
  </div>`;
}

function renderPlan() {
  const p = planP();
  if (!p) return '<p class="note">The plan is still loading.</p>';
  if (planBudget === null || planBudget > p.budget.max) planBudget = p.budget.default;

  const rank = p.rank || {};
  // The ladder ships with the plan, so the rank card cannot drift from the
  // definition the planner uses.
  const ladder = p.ladder || [];
  const rung = Math.min(ladder.length - 1, Math.max(0, rank.index || 0));
  const appointment = p.appointment;
  const primary = p.primary;
  const others = (p.moves || []).filter((m) => !primary || m.id !== primary.id).slice(0, 4);
  const signs = (p.badges || []).filter((b) => b.got).length;

  return `
    <section class="plan-hero">
      <div class="plan-copy">
        <span class="kicker">The captain's table</span>
        <h2 class="plan-headline">${esc(p.headline)}</h2>
        <p class="plan-sub">${esc(p.subhead)}</p>
        ${primary ? planMove(primary, true) : '<div class="plan-primary"><h3>Nothing left to chase this season.</h3><p class="note">The ledger keeps the record. The next pool needs one line in schedule.json.</p></div>'}
        ${others.length ? `<div class="plan-rest"><span class="kicker">Also worth doing</span>${others.map((m) => planMove(m)).join('')}</div>` : ''}
      </div>
      <aside class="plan-aside">
        <div class="rank-card">
          <span class="kicker">Voyage rank</span>
          <div class="rank-name">${esc(rank.label || '—')}</div>
          <div class="rank-meta">${fmt(rank.closed || 0)} of ${fmt(rank.total || 5)} tiers closed</div>
          <div class="rank-ladder" role="img" aria-label="Rank ${esc(rank.label || '')}">
            ${ladder.map((name, i) => `<span class="${i <= rung ? 'on' : ''}" title="${esc(name)}"></span>`).join('')}
          </div>
          <p class="rank-hint">${esc(rank.hint || '')}</p>
        </div>
        ${planActivation(p.activation)}
        ${appointment ? `<div class="appointment">
          <span class="plan-kind">${esc(planKindLabel(appointment.kind))} · next appointment</span>
          <b>${esc(appointment.label)}</b>
          <div class="appointment-clock">${planClock(appointment.at, appointment.end)}</div>
          <div class="appointment-when">${esc(planWhen(appointment.at))}</div>
          <p class="note">${esc(appointment.note)}</p>
          <div class="row-actions"><button class="action ghost" data-attend="${esc(appointment.id)}" data-attended="${appointment.attended ? '1' : '0'}">${appointment.attended ? 'Attended ✓ — undo' : 'I was there'}</button></div>
        </div>` : ''}
        <div class="plan-side-note">${p.projection.per_hour
          ? `<b>${fmt(p.projection.chests_left || 0)}</b> chests fit in ${hours(p.projection.planned_hours)} of play before the close${p.projection.hours_per_day ? ` — ${fmt(p.projection.hours_per_day, 1)} h/day this week, or the boosted window if longer` : ', including the boosted window'}.`
          : `No measured rate yet. A few minutes of chests will turn the ${hours(p.projection.hours_left)} left into a chest budget.`}</div>
      </aside>
    </section>

    <div class="plan-grid">
      <section class="panel chart-panel">
        <div class="panel-head"><div><span class="kicker">The chart</span><h2>Five tiers, five different races</h2></div>
          <span class="count-badge">${fmt(rank.closed || 0)}/5 closed</span></div>
        <div class="chart-list">${(p.tiers || []).map(planTierRow).join('')}</div>
        <p class="note">${p.projection.season_over
          ? 'The pool is closed. The collection and the record stay; the odds column is blank because there is nothing left to draw from.'
          : `Expected chests is the coupon-collector cost of the items still missing, not a promise.${p.projection.per_hour ? ` “Before the close” assumes ${fmt(p.budget.default, 0)} more chests, about ${esc(hours(p.budget.default / p.projection.per_hour))} of play at your measured pace.` : ' The odds need a measured rate first: play a few matches and the table will price the time as well.'}`}</p>
      </section>

      <section class="panel whatif-panel">
        <div class="panel-head"><div><span class="kicker">What if</span><h2>Price a budget</h2></div></div>
        ${p.projection.season_over
          ? '<p class="note">The pool is closed, so there is nothing left to price. This panel comes back with the next season.</p>'
          : `<label class="plan-slider">
          <span>Chests before the season closes</span>
          <input id="plan-budget" type="range" min="0" max="${p.budget.max}" step="1" value="${planBudget}" aria-label="Chests before the season closes"${p.projection.per_hour ? '' : ' disabled'}>
          <output id="plan-budget-out">${fmt(planBudget, 0)} chests</output>
        </label>
        <div class="whatif-out">
          <div><b id="plan-math-token">—</b><span>token, today’s rate</span></div>
          <div><b id="plan-math-window">—</b><span>token, best window</span></div>
          <div><b id="plan-math-outfit">—</b><span>any new gold outfit</span></div>
          <div><b id="plan-math-tier">—</b><span>closing the chase</span></div>
        </div>
        <p class="note" id="plan-math-note">—</p>
        <p class="note">${!p.projection.per_hour
          ? 'Same trials, different multipliers. The row needs a measured rate before it can price the window.'
          : p.rates.best_label
            ? `Same trials, different multipliers. The window row uses only the chests that fit in ${esc(p.rates.best_label)}${p.rates.best_at ? ` (${esc(planWhen(p.rates.best_at))})` : ''}${p.rates.best_hours ? `, ${esc(hours(p.rates.best_hours))}` : ''} at 1 in ${fmt(p.rates.best_one_in, 0)}.`
            : 'Same trials, different multipliers. There is no boosted window left in this schedule, so the window row is blank.'}</p>`}
      </section>
    </div>

    <div class="plan-bottom">
      <section class="panel timeline-panel">
        <div class="panel-head"><div><span class="kicker">The calendar</span><h2>What happens next</h2></div>
          <div class="row-actions">
            <a class="action ghost" href="${api('/api/calendar.ics')}" download>Add dates (.ics)</a>
          </div></div>
        ${planTimeline()}
        <p class="note">Times are shown in your local timezone. Schedule data is editable in <code>schedule.json</code>; the embedded copy covers Treasure Hunters.</p>
      </section>
      <section class="panel stamp-panel">${planStamps()}
        <p class="note">A stamp is earned from the ledger, never from visiting this tab. ${signs ? 'The record is the reward.' : 'The first one is a single chest away.'}</p>
      </section>
    </div>

    <p class="plan-foot"><span>${p.projection.per_hour
      ? `Plan priced on ${hours(p.projection.planned_hours || 0)} of play, with ${fmt(p.projection.hours_left, 1)} h left in the season.`
      : `No measured rate yet: the boosted session is ${hours(p.projection.boost_hours || 0)}, with ${fmt(p.projection.hours_left, 1)} h left in the season.`}</span>
      <span>Guaranteed rewards come from Epic’s calendar; probabilities come from your chests.</span></p>`;
}

/* The budget is priced on the server: the survival maths lives in plan.rs and
   the page only fetches and formats the numbers. A debounce keeps a drag from
   firing a request per pixel. */
let planWhatIfSeq = 0;
let planWhatIfTimer = null;

function paintPlanMath() {
  const p = planP();
  const slider = $('#plan-budget');
  if (!p || !slider) return;
  const n = Number(slider.value);
  planBudget = n;
  const out = $('#plan-budget-out');
  if (out) out.textContent = `${fmt(n)} chests`;
  const set = (id, value) => { const el = document.getElementById(id); if (el) el.textContent = value; };
  // No measured rate, no odds. The chart already says so; the panel must
  // not invent a 13% at the slider's default instead.
  if (!p.projection.per_hour) {
    ['plan-math-token', 'plan-math-window', 'plan-math-outfit', 'plan-math-tier'].forEach((id) => set(id, '—'));
    const note = $('#plan-math-note');
    if (note) note.textContent = 'The odds need a measured pace first. Open a few chests and this panel prices them.';
    return;
  }
  clearTimeout(planWhatIfTimer);
  planWhatIfTimer = setTimeout(priceBudget, 60);
}

async function priceBudget() {
  const p = planP();
  const slider = $('#plan-budget');
  if (!p || !slider) return;
  const seq = ++planWhatIfSeq;
  const set = (id, value) => { const el = document.getElementById(id); if (el) el.textContent = value; };
  try {
    const r = await fetch(api(`/api/whatif?chests=${encodeURIComponent(slider.value)}`), { cache: 'no-store' });
    if (!r.ok) throw new Error('HTTP ' + r.status);
    const w = await r.json();
    if (seq !== planWhatIfSeq) return; // a newer budget already asked
    const chance = (v) => (v === null || v === undefined ? '—' : pct(v));
    set('plan-math-token', chance(w.token));
    set('plan-math-window', chance(w.window));
    set('plan-math-outfit', chance(w.outfit));
    set('plan-math-tier', chance(w.chase));
    const note = $('#plan-math-note');
    if (note) {
      let text = w.hours === null
        ? 'The odds need a measured rate first; the slider can only price a chest budget.'
        : `${fmt(w.chests)} chests is about ${hours(w.hours)} at your measured ${fmt(p.projection.per_hour, 0)} chests per hour.`;
      if (w.window_chests !== null && w.window_chests < w.chests) {
        text += ` Only ${fmt(w.window_chests)} of them fit in the ${hours(p.rates.best_hours)} window.`;
      }
      note.textContent = text;
    }
  } catch (e) {
    if (seq !== planWhatIfSeq) return;
    ['plan-math-token', 'plan-math-window', 'plan-math-outfit', 'plan-math-tier'].forEach((id) => set(id, '—'));
    const note = $('#plan-math-note');
    if (note) note.textContent = 'The budget could not be priced: ' + e.message;
  }
}

/* Attendance is a ledger fact. Posting it here means every surface (the plan,
   the overview and the calendar) reads the same tick-off. */
async function setAttended(id, attended, button) {
  button.disabled = true;
  try {
    state = await post('/api/attendance', { id, attended });
    renderActive(true);
  } catch (e) {
    toast(e.message, true);
    button.disabled = false;
  }
}

async function setTokenActivation(activated, button) {
  button.disabled = true;
  try {
    const body = { activated };
    if (activated) {
      const at = planActivationValue();
      if (at !== undefined) body.at = at;
    }
    state = await post('/api/token/activate', body);
    renderHeader();
    renderActive(true);
    toast(activated ? 'Pirate Shop activation recorded.' : 'Pirate Shop activation undone.');
  } catch (e) {
    toast(e.message, true);
    button.disabled = false;
  }
}

function bindPlan() {
  const slider = $('#plan-budget');
  if (slider) {
    slider.addEventListener('input', paintPlanMath);
    slider.addEventListener('change', paintPlanMath);
  }
  const root = $('#plan');
  if (root) {
    // Delegated so a re-render cannot stack listeners, and the button carries
    // the current state so two clicks toggle once, not twice.
    root.onclick = (e) => {
      const activation = e.target.closest('[data-token-activate]');
      if (activation) {
        setTokenActivation(activation.dataset.tokenActivate === '1', activation);
        return;
      }
      const btn = e.target.closest('[data-attend]');
      if (btn) setAttended(btn.dataset.attend, btn.dataset.attended !== '1', btn);
    };
  }
  paintPlanMath();
}

function tickPlan() {
  if (!state) return;
  const now = state.now || Math.floor(Date.now() / 1000);
  $$('[data-plan-at]').forEach((el) => {
    const at = Number(el.dataset.planAt);
    const end = Number(el.dataset.planEnd || 0);
    let text;
    if (end && now >= at && now < end) text = `live · ${countdown(end - now)} left`;
    else if (now >= at) text = 'now';
    else text = countdown(at - now);
    el.textContent = text;
  });
}

// A new ledger revision means the plan changed. Re-render unless the player is
// dragging the budget slider, which a redraw would interrupt.
function pollPlan() {
  if (document.activeElement && document.activeElement.id === 'plan-budget') return;
  const el = document.getElementById('plan');
  if (el) el.dataset.ready = '0';
  renderActive(true);
}

window.DoubloonPlan = { render: renderPlan, bind: bindPlan, tick: tickPlan, poll: pollPlan };
