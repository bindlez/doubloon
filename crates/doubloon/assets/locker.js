'use strict';

/* The optional locker: any cosmetics the player wants to keep track of.
   Everything stays local. The tab is deliberately catalogue-free — Doubloon
   accepts a pasted list or a CSV/TSV/JSON file and never signs in to Epic or
   calls a third-party site. Exposed as DoubloonLocker so app.js can resolve the
   tab at render time. */

let locker = null;
let lockerError = '';
let lockerBusy = false;
let lockerQuery = '';
let lockerKind = 'all';

const LOCKER_PAGE = 250;
const LOCKER_FILE_MAX = 8 * 1024 * 1024;

// One lowercase haystack per row, built once, so a keystroke in the search box
// does not lowercase every name, rarity and source in a 50,000-row locker.
function indexLocker(data) {
  data.items = (data.items || []).map((it) => ({
    ...it,
    _q: `${it.name} ${it.rarity || ''} ${it.source || ''}`.toLowerCase(),
  }));
  return data;
}

function filteredLocker() {
  const q = lockerQuery.trim().toLowerCase();
  return (locker?.items || []).filter(
    (it) => (lockerKind === 'all' || it.kind === lockerKind) && (!q || it._q.includes(q)),
  );
}

function lockerRow(it) {
  return `<tr>
    <td>${esc(it.name)}</td>
    <td>${esc(it.kind_label || it.kind || 'Other')}</td>
    <td>${it.rarity ? esc(it.rarity) : '<span class="note">—</span>'}</td>
    <td>${it.source ? esc(it.source) : '<span class="note">—</span>'}</td>
    <td class="num"><button class="action ghost small" data-locker-remove="${esc(it.id)}"
      aria-label="Remove ${esc(it.name)} from the locker">Remove</button></td>
  </tr>`;
}

function lockerRowsHtml(items) {
  if (!items.length) {
    return '<tr><td colspan="5" class="note">No cosmetics match that search.</td></tr>';
  }
  return items.slice(0, LOCKER_PAGE).map(lockerRow).join('');
}

function updateLockerRows() {
  const items = filteredLocker();
  const body = $('#locker-rows');
  if (!body) return;
  body.innerHTML = lockerRowsHtml(items);
  const count = $('#locker-count');
  if (count) {
    count.textContent = locker.total
      ? `showing ${fmt(Math.min(items.length, LOCKER_PAGE))} of ${fmt(items.length)} match${
          items.length === 1 ? '' : 'es'
        } · ${fmt(locker.total)} tracked`
      : '';
  }
  const more = $('#locker-more');
  if (more) {
    more.hidden = items.length <= LOCKER_PAGE;
    more.textContent = items.length > LOCKER_PAGE
      ? `Showing the first ${fmt(LOCKER_PAGE)}. Narrow the search or pick a type to see the rest.`
      : '';
  }
}

function renderLocker() {
  if (!locker) {
    return `<div class="card"><h2>Locker</h2><p class="note">Opening your locker…</p></div>`;
  }
  const l = locker;
  const kinds = l?.kinds || [];
  const total = l?.total || 0;
  const items = l ? filteredLocker() : [];

  const kindOptions = ['<option value="all">All types</option>']
    .concat(
      kinds.map(
        (k) =>
          `<option value="${esc(k.key)}" ${lockerKind === k.key ? 'selected' : ''}>${esc(
            k.label,
          )} (${fmt(k.count)})</option>`,
      ),
    )
    .join('');

  // Rarity is whatever the import said, so this is a tally of the words that are
  // actually in the locker rather than a fixed tier list.
  const rarities = (l.rarities || []).slice(0, 6);
  const rarityChips = rarities
    .map((r) => `<span class="chip">${esc(r.name)} <b>${fmt(r.count)}</b></span>`)
    .join('');

  return `
    <div class="hero">
      <div class="big">${fmt(total)}<small> cosmetics</small></div>
      <div class="meta">tracked locally<br><b>${fmt(kinds.length)}</b> type${kinds.length === 1 ? '' : 's'}</div>
      <div class="meta" style="margin-left:auto;text-align:right">
        optional<br><span class="note">no account · nothing leaves this machine</span>
      </div>
    </div>
    ${rarityChips ? `<div class="chips locker-rarities">${rarityChips}</div>` : ''}

    ${lockerError
      ? `<div class="warn locker-error"><span>${esc(lockerError)}</span>
          <button class="action ghost small" id="locker-retry">Try again</button></div>`
      : ''}

    <div class="card">
      <h2>Import a list</h2>
      <p class="note" style="margin-bottom:12px">
        One cosmetic per line, or a CSV/TSV/JSON file with a name column and optional
        type, rarity and source. Every row you import is treated as owned, except rows
        whose <code>owned</code> column is false. Re-importing the same names updates
        them instead of duplicating them.${l.limit ? ` One import keeps up to ${fmt(l.limit)} rows.` : ''}
      </p>
      <label class="field"><span>paste list</span>
        <textarea id="locker-paste" rows="6" spellcheck="false"
          placeholder="name,type,rarity,source&#10;Midas,outfit,Legendary,Item Shop&#10;Renegade Raider,outfit,Rare,Season 1"></textarea>
      </label>
      <div class="row-actions locker-import">
        <input type="file" id="locker-file" accept=".csv,.tsv,.txt,.json,text/csv,text/plain,application/json"
          aria-label="Choose a cosmetic list to load into the box">
        <button class="action" id="locker-import" ${lockerBusy ? 'disabled' : ''}>Import list</button>
        <a class="action ghost" href="${api('/api/locker/export?format=csv')}" download>Export CSV</a>
        <a class="action ghost" href="${api('/api/locker/export?format=json')}" download>Export JSON</a>
      </div>
      <p class="note" style="margin-top:12px">
        Import is local and manual: Doubloon never signs in to Epic and never calls a
        third-party site. <a href="https://fnlocker.gg" target="_blank" rel="noopener noreferrer">FNLOCKER.GG</a>
        syncs a locker through Epic on its own site and publishes no export or third-party
        API; its terms prohibit automated access. Copy the names you want from there (or
        use an export you already have) and paste them above.
      </p>
    </div>

    <div class="card">
      <h2>Tracked cosmetics <span class="note" id="locker-count"></span></h2>
      ${items.length || lockerQuery || lockerKind !== 'all'
        ? `<div class="locker-tools">
            <input type="search" id="locker-q" value="${esc(lockerQuery)}"
              placeholder="Search name, rarity or source" aria-label="Search your locker">
            <select id="locker-kind" aria-label="Filter by cosmetic type">${kindOptions}</select>
          </div>
          <div class="table-scroll">
            <table class="locker-table">
              <thead><tr><th>name</th><th>type</th><th>rarity</th><th>source</th><th class="num"></th></tr></thead>
              <tbody id="locker-rows"></tbody>
            </table>
          </div>
          <p class="note" id="locker-more" hidden></p>`
        : `<div class="scan-empty">
            Nothing tracked yet. Paste a list above, or import a CSV you already have.
            This tab is optional — chests, passes and odds work without it.
          </div>`}
    </div>`;
}

async function loadLocker() {
  if (lockerBusy) return;
  lockerBusy = true;
  try {
    const r = await fetch(api('/api/locker'), { cache: 'no-store' });
    const data = await r.json();
    if (!r.ok) throw new Error(data.error || `HTTP ${r.status}`);
    locker = indexLocker(data);
    lockerError = '';
  } catch (e) {
    locker = { total: 0, kinds: [], items: [] };
    lockerError = `Could not open the locker: ${e.message}`;
  } finally {
    lockerBusy = false;
    // A slow load can finish after the user moved on; do not redraw that tab.
    if (tab === 'locker') renderActive(true);
  }
}

function bindLocker() {
  const root = $('#locker');
  const retry = $('#locker-retry');
  if (retry) {
    // Clearing the row is what makes bindLocker start the fetch again.
    retry.onclick = () => {
      locker = null;
      lockerError = '';
      renderActive(true);
    };
  }
  if (!locker) {
    loadLocker();
    return;
  }

  const file = $('#locker-file');
  if (file) {
    file.onchange = async () => {
      const picked = file.files && file.files[0];
      if (!picked) return;
      if (picked.size > LOCKER_FILE_MAX) {
        toast('That list is larger than 8 MB — split it into two imports.', true);
        return;
      }
      try {
        const text = await picked.text();
        const box = $('#locker-paste');
        if (box) box.value = text;
        // Clear the input so picking the same file again still fires onchange.
        file.value = '';
        toast(`Loaded ${picked.name} — press Import list.`);
      } catch (e) {
        toast(`Could not read that file: ${e.message}`, true);
      }
    };
  }

  const search = $('#locker-q');
  if (search) {
    search.oninput = () => {
      lockerQuery = search.value;
      updateLockerRows();
    };
  }
  const kind = $('#locker-kind');
  if (kind) {
    kind.onchange = () => {
      lockerKind = kind.value;
      updateLockerRows();
    };
  }

  root.onclick = async (e) => {
    if (e.target.closest('#locker-import')) {
      if (lockerBusy) return;
      const text = $('#locker-paste')?.value || '';
      if (!text.trim()) {
        toast('Paste a list or choose a file first.', true);
        return;
      }
      const button = $('#locker-import');
      if (button) button.disabled = true;
      lockerBusy = true;
      try {
        const r = await fetch(api('/api/locker/import'), {
          method: 'POST',
          headers: { 'Content-Type': 'text/plain; charset=utf-8' },
          body: text,
        });
        const data = await r.json();
        if (!r.ok || data.ok === false) throw new Error(data.error || `HTTP ${r.status}`);
        locker = indexLocker(data);
        lockerError = '';
        // Show what just arrived rather than leaving a stale filter over it.
        lockerQuery = '';
        lockerKind = 'all';
        const bits = [`${fmt(data.added)} new`];
        if (data.duplicates) bits.push(`${fmt(data.duplicates)} duplicate`);
        if (data.skipped) bits.push(`${fmt(data.skipped)} skipped`);
        lockerBusy = false;
        renderActive(true);
        if (data.truncated) {
          toast(
            `Imported ${fmt(data.added)}. One import keeps the first ${fmt(data.limit)} rows; ` +
              `${fmt(data.truncated)} were left out — split the list to get them.`,
            true,
          );
        } else {
          toast(`Locker updated · ${bits.join(' · ')}`);
        }
      } catch (err) {
        toast(err.message, true);
        if (button) button.disabled = false;
        lockerBusy = false;
      }
      return;
    }

    const remove = e.target.closest('[data-locker-remove]');
    if (remove) {
      remove.disabled = true;
      try {
        locker = indexLocker(await post('/api/locker/remove', { id: remove.dataset.lockerRemove }));
        renderActive(true);
        toast('Removed from your locker.');
      } catch (err) {
        remove.disabled = false;
        toast(err.message, true);
      }
    }
  };

  updateLockerRows();
}

window.DoubloonLocker = { render: renderLocker, bind: bindLocker };
