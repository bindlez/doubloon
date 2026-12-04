'use strict';

/* The quest tracker. Quests are read from a quest screen by the Scan tab (a
   candidate, never a write), typed by hand, or nudged a click at a time. The
   list is fetched only when this tab is open, like the locker, so a long quest
   history is not part of the two-second poll. */

let quests = null;
let questsError = '';
let questsBusy = false;
let questFilter = 'open';
let questQuery = '';

function nextResetUtc(weekday) {
  // Fortnite resets at 00:00 UTC: every day for dailies, Thursday for weeklies.
  const now = Date.now();
  const at = new Date(now);
  const target = new Date(Date.UTC(at.getUTCFullYear(), at.getUTCMonth(), at.getUTCDate()));
  if (weekday === null) {
    target.setUTCDate(target.getUTCDate() + 1);
  } else {
    const add = ((weekday - target.getUTCDay() + 7) % 7) || 7;
    target.setUTCDate(target.getUTCDate() + add);
  }
  return Math.max(0, Math.round((target.getTime() - now) / 1000));
}

function filteredQuests() {
  const q = questQuery.trim().toLowerCase();
  return (quests?.quests || []).filter((x) => {
    if (questFilter === 'open' && x.done) return false;
    if (questFilter === 'done' && !x.done) return false;
    if (!q) return true;
    return `${x.title} ${x.group}`.toLowerCase().includes(q);
  });
}

function questRowHtml(x) {
  const percent = Math.round((x.frac || 0) * 100);
  return `<div class="quest ${x.done ? 'done' : ''}" data-quest-row="${esc(x.id)}">
    <div class="quest-head">
      <span>${esc(x.title)}</span>
      ${x.xp ? `<b>${fmt(x.xp)} XP</b>` : '<b class="note">—</b>'}
    </div>
    <div class="bar" title="${percent}%"><div class="fill" style="width:${(x.frac * 100).toFixed(1)}%"></div></div>
    <div class="quest-meta">
      <span>${fmt(x.have)} / ${fmt(x.want)}</span>
      <span>${x.done ? 'complete' : `${fmt(x.left)} to go`}</span>
    </div>
    <div class="quest-controls">
      <button class="action ghost small" data-quest-dec aria-label="one less ${esc(x.title)}">−</button>
      <input class="quest-input" type="number" inputmode="numeric" min="0" max="1000000"
        value="${x.have}" data-quest-have aria-label="progress for ${esc(x.title)}">
      <button class="action small" data-quest-inc aria-label="one more ${esc(x.title)}">+1</button>
      <label class="quest-target">target
        <input type="number" inputmode="numeric" min="1" max="1000000" value="${x.want}"
          data-quest-want aria-label="target for ${esc(x.title)}">
      </label>
      <button class="action ghost small" data-quest-remove aria-label="stop tracking ${esc(x.title)}">Remove</button>
    </div>
  </div>`;
}

function questsListHtml(items) {
  if (!items.length) {
    return `<div class="scan-empty">${
      quests.open || quests.done
        ? 'Nothing matches that filter.'
        : 'No quests tracked yet. Read a quest screen in Scan, or add one below.'
    }</div>`;
  }
  const groups = new Map();
  for (const x of items) {
    const key = x.group || 'Quests';
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(x);
  }
  return Array.from(groups)
    .map(
      ([group, rows]) => `<div class="quest-group">
        <h3>${esc(group)}</h3>
        ${rows.map(questRowHtml).join('')}
      </div>`,
    )
    .join('');
}

function scanCardHtml() {
  const scan = quests.scan || [];
  if (!scan.length) {
    return `<div class="card">
      <h2>From your screen</h2>
      <p class="note">Open the quest screen in Fortnite, press <b>Read screen</b> in Scan, then come
      back here. Nothing is tracked until you press Track.</p>
      <button class="action ghost" data-goto="scan">Read screen</button>
    </div>`;
  }
  const tracked = new Set((quests.quests || []).map((x) => x.id));
  return `<div class="card">
    <h2>From your last scan <span class="note">${ago(quests.scan_at)}</span></h2>
    <p class="note" style="margin-bottom:10px">These are readings, not records. Tracking one writes
    its progress; reading the same screen again updates the row instead of adding another.</p>
    <div class="scan-hits">
      ${scan
        .map(
          (x) => `<div class="scan-hit">
            <div class="scan-hit-main"><span>${esc(x.title)}</span>
              <span class="scan-values">${fmt(x.have)} / ${fmt(x.want)}</span>
              ${x.xp ? `<span class="note">${fmt(x.xp)} XP</span>` : ''}</div>
            <button class="action ${tracked.has(x.id) ? 'ghost' : ''}" data-quest-scan="${esc(x.id)}">
              ${tracked.has(x.id) ? 'Update' : 'Track'}
            </button>
          </div>`,
        )
        .join('')}
    </div>
    <div class="row-actions" style="margin-top:12px">
      <button class="action ghost" data-quest-scan-all>Track all ${fmt(scan.length)}</button>
    </div>
  </div>`;
}

function renderQuests() {
  if (!quests) {
    return `<div class="card"><h2>Quests</h2><p class="note">${
      questsError ? esc(questsError) : 'Opening your quest list…'
    }</p></div>`;
  }
  const q = quests;
  const items = filteredQuests();
  const daily = countdown(nextResetUtc(null));
  const weekly = countdown(nextResetUtc(4));
  const filters = [
    ['open', `open ${fmt(q.open || 0)}`],
    ['done', `done ${fmt(q.done || 0)}`],
    ['all', `all ${fmt(q.total || 0)}`],
  ]
    .map(
      ([key, label]) =>
        `<button class="chip ${questFilter === key ? 'on' : ''}" data-quest-filter="${key}">${label}</button>`,
    )
    .join('');

  return `
    <div class="hero">
      <div class="big">${fmt(q.open || 0)}<small> open quest${q.open === 1 ? '' : 's'}</small></div>
      <div class="meta"><b>${fmt(q.xp_open || 0)}</b> XP on the table<br>
        <span class="note">${fmt(q.done || 0)} complete · ${fmt(q.xp_done || 0)} XP earned</span></div>
      <div class="meta" style="margin-left:auto;text-align:right">
        daily reset in <b>${daily}</b><br>
        <span class="note">weekly in ${weekly} · 00:00 UTC</span>
      </div>
    </div>

    ${questsError ? `<div class="warn"><span>${esc(questsError)}</span></div>` : ''}

    ${scanCardHtml()}

    <div class="card">
      <h2>Tracked quests</h2>
      <div class="quest-tools">
        <div class="chips" id="quest-filters">${filters}</div>
        <input type="search" id="quest-q" value="${esc(questQuery)}"
          placeholder="Search quests" aria-label="Search your quests">
      </div>
      <div id="quest-list">${questsListHtml(items)}</div>
      <p class="note" style="margin-top:12px">Progress is yours to keep: a finished quest stays in the
      list with its XP marked earned, and a new season's quests start as new rows.</p>
    </div>

    <div class="card">
      <h2>Add a quest by hand</h2>
      <p class="note" style="margin-bottom:10px">For a quest the screen reader missed, or one you
      are planning. Type the target the game shows (5 for <code>2 / 5</code>).</p>
      <div class="quest-add">
        <label class="field"><span>quest</span>
          <input type="text" id="quest-title" maxlength="120" placeholder="Search 5 chests">
        </label>
        <label class="field"><span>target</span>
          <input type="number" id="quest-want" inputmode="numeric" min="1" max="1000000" value="5">
        </label>
        <label class="field"><span>XP</span>
          <input type="number" id="quest-xp" inputmode="numeric" min="0" max="100000000" value="0">
        </label>
        <button class="action" id="quest-add" ${questsBusy ? 'disabled' : ''}>Track quest</button>
      </div>
    </div>`;
}

async function loadQuests() {
  if (questsBusy) return;
  questsBusy = true;
  try {
    const r = await fetch(api('/api/quests'), { cache: 'no-store' });
    const data = await r.json();
    if (!r.ok) throw new Error(data.error || `HTTP ${r.status}`);
    quests = data;
    questsError = '';
  } catch (e) {
    quests = { open: 0, done: 0, total: 0, xp_open: 0, quests: [], scan: [] };
    questsError = `Could not open your quests: ${e.message}`;
  } finally {
    questsBusy = false;
    if (tab === 'quests') renderActive(true);
  }
}

async function questPost(path, body) {
  questsBusy = true;
  try {
    quests = await post(path, body);
    questsError = '';
    return quests;
  } finally {
    questsBusy = false;
  }
}

function bindQuests() {
  const root = $('#quests');
  if (!quests) {
    loadQuests();
    return;
  }

  const search = $('#quest-q');
  if (search) {
    search.oninput = () => {
      questQuery = search.value;
      const list = $('#quest-list');
      if (list) list.innerHTML = questsListHtml(filteredQuests());
    };
  }

  const add = $('#quest-add');
  if (add) {
    add.onclick = async () => {
      const title = ($('#quest-title')?.value || '').trim();
      const want = Number($('#quest-want')?.value || 0);
      const xp = Number($('#quest-xp')?.value || 0);
      if (!title) return toast('Give the quest a title first.', true);
      if (!Number.isFinite(want) || want < 1) return toast('Target must be at least 1.', true);
      add.disabled = true;
      try {
        await questPost('/api/quests/track', {
          title,
          group: 'Quests',
          have: 0,
          want: Math.round(want),
          xp: Number.isFinite(xp) ? Math.round(xp) : 0,
          source: 'manual',
        });
        toast(`Tracking "${title}".`);
        renderActive(true);
      } catch (e) {
        add.disabled = false;
        toast(e.message, true);
      }
    };
  }

  root.onclick = async (e) => {
    const filter = e.target.closest('[data-quest-filter]');
    if (filter) {
      questFilter = filter.dataset.questFilter;
      renderActive(true);
      return;
    }

    const track = e.target.closest('[data-quest-scan]');
    if (track) {
      const row = (quests.scan || []).find((x) => x.id === track.dataset.questScan);
      if (!row) return;
      track.disabled = true;
      try {
        await questPost('/api/quests/track', { quests: [row] });
        toast(`Tracking "${row.title}".`);
        renderActive(true);
      } catch (err) {
        track.disabled = false;
        toast(err.message, true);
      }
      return;
    }

    if (e.target.closest('[data-quest-scan-all]')) {
      const rows = quests.scan || [];
      if (!rows.length) return;
      try {
        await questPost('/api/quests/track', { quests: rows });
        toast(`Tracked ${fmt(rows.length)} quest${rows.length === 1 ? '' : 's'}.`);
        renderActive(true);
      } catch (err) {
        toast(err.message, true);
      }
      return;
    }

    const rowEl = e.target.closest('[data-quest-row]');
    if (!rowEl) return;
    const id = rowEl.dataset.questRow;
    const nudge = (delta) => {
      questPost('/api/quests/set', { id, delta })
        .then(() => renderActive(true))
        .catch((err) => toast(err.message, true));
    };
    if (e.target.closest('[data-quest-inc]')) return nudge(1);
    if (e.target.closest('[data-quest-dec]')) return nudge(-1);
    if (e.target.closest('[data-quest-remove]')) {
      const button = e.target.closest('[data-quest-remove]');
      button.disabled = true;
      try {
        await questPost('/api/quests/remove', { id });
        toast('Stopped tracking that quest.');
        renderActive(true);
      } catch (err) {
        button.disabled = false;
        toast(err.message, true);
      }
    }
  };

  // A typed progress or target is a value, not a delta. An emptied field is not
  // zero: put the stored number back instead of clearing the row.
  root.onchange = async (e) => {
    const rowEl = e.target.closest('[data-quest-row]');
    if (!rowEl) return;
    const id = rowEl.dataset.questRow;
    const read = (el) => {
      const n = Number(el.value);
      return Number.isFinite(n) ? Math.round(n) : null;
    };
    try {
      if (e.target.matches('[data-quest-have]')) {
        const have = read(e.target);
        if (have === null || have < 0) return renderActive(true);
        await questPost('/api/quests/set', { id, have });
      } else if (e.target.matches('[data-quest-want]')) {
        const want = read(e.target);
        if (want === null || want < 1) {
          toast('Target must be at least 1.', true);
          return renderActive(true);
        }
        await questPost('/api/quests/set', { id, want });
      } else {
        return;
      }
      renderActive(true);
    } catch (err) {
      toast(err.message, true);
      renderActive(true);
    }
  };
}

/// Opening the tab is a read: the Scan tab may have found new candidates (or you
/// may have progressed a quest) since the list was last loaded. One fetch per
/// open. Mutations replace `quests` from their own response, and `bind` never
/// fetches when it already has a list, so this cannot turn into a poll.
function refreshQuests() {
  loadQuests();
}

window.DoubloonQuests = { render: renderQuests, bind: bindQuests, refresh: refreshQuests };
