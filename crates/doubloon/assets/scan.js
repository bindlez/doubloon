'use strict';

/* The Scan tab: whole-window OCR, pass readings, and the boxes over the frame.
   It loads after app.js and uses the dashboard's shared helpers (api, post,
   esc, fmt, toast, changePass, renderActive). Exposed as DoubloonScan so the
   tab table never depends on which script ran first. */

let scanResult = null;
let scanAt = 0;
let scanBusy = false;
let studyState = null;
let studyTimer = null;

function paintStudy() {
  const stateEl = document.getElementById('study-state');
  if (!stateEl) return;
  const s = studyState;
  const set = (id, text) => {
    const el = document.getElementById(id);
    if (el) el.textContent = text;
  };
  stateEl.textContent = s ? (s.on ? `recording every ${Math.round(s.interval_ms / 1000)} s` : 'off') : '';
  set('study-dir', (s && s.dir) || '—');
  set(
    'study-counts',
    s
      ? `${fmt(s.scans)} scans · ${fmt(s.saved)} frames · ${fmt(s.chests)} chests` +
        (s.skipped ? ` · ${fmt(s.skipped)} unchanged` : '')
      : '—'
  );
  const c = s && s.last_chest;
  set(
    'study-chest',
    c
      ? `${c.text || 'chest'} · ${fmt(c.confidence)}% · region ${Math.round((c.roi?.x || 0) * 100)}%, ${Math.round((c.roi?.y || 0) * 100)}%`
      : 'none yet'
  );
  const err = document.getElementById('study-error');
  if (err) {
    err.hidden = !(s && s.last_error);
    err.textContent = (s && s.last_error) || '';
  }
  const start = document.getElementById('study-start');
  const stop = document.getElementById('study-stop');
  if (start) start.disabled = !!(s && s.on);
  if (stop) stop.disabled = !(s && s.on);
}

async function loadStudy() {
  try {
    const res = await fetch(api('/api/study'), { cache: 'no-store' });
    if (res.ok) studyState = await res.json();
  } catch (e) {
    /* keep the last numbers rather than blanking the card */
  }
  paintStudy();
}

function pollStudy() {
  if (studyTimer) return;
  studyTimer = setInterval(() => {
    if (tab === 'scan') loadStudy();
  }, 4000);
}

const pixelBox = (b, frame) =>
  `left:${((b.x / frame.w) * 100).toFixed(2)}%;top:${((b.y / frame.h) * 100).toFixed(2)}%;` +
  `width:${((b.w / frame.w) * 100).toFixed(2)}%;height:${((b.h / frame.h) * 100).toFixed(2)}%`;
const normBox = (b) =>
  `left:${(b.x * 100).toFixed(2)}%;top:${(b.y * 100).toFixed(2)}%;` +
  `width:${(b.w * 100).toFixed(2)}%;height:${(b.h * 100).toFixed(2)}%`;

function questGroup(g) {
  const rows = (g.quests || [])
    .map((q) => {
      const frac = q.progress
        ? Math.min(1, q.progress[0] / Math.max(1, q.progress[1]))
        : null;
      return `<div class="quest">
        <div class="quest-head">
          <span>${esc(q.text)}</span>
          ${q.progress ? `<b>${fmt(q.progress[0])}/${fmt(q.progress[1])}</b>` : ''}
          ${q.xp ? `<span class="note">${fmt(q.xp)} XP</span>` : ''}
        </div>
        ${frac !== null ? `<div class="bar"><div class="fill" style="width:${(frac * 100).toFixed(1)}%"></div></div>` : ''}
      </div>`;
    })
    .join('');
  return `<div class="quest-group"><h3>${esc(g.title)}</h3>${rows}</div>`;
}

function menuCardHtml(m) {
  const sel = m.selected || null;
  const isEdit = m.kind === 'edit_style';
  const isReward = m.kind === 'reward';
  const title = isReward ? 'Battle Pass reward' : isEdit ? 'Edit Style' : 'Locker';
  const tab = (m.tab || '').replace(/_/g, ' ');
  const via = m.at
    ? `read by doubloon-eye${m.read_ms ? ` · ${fmt(m.read_ms)} ms` : ''}`
    : 'from this scan';
  return `<div class="card">
    <h2>${title} on screen <span class="note">${via}</span></h2>
    <div class="kv">
      <div class="k">${isReward ? 'type' : 'tab'}</div><div class="v">${esc(tab || '—')}${m.total ? ` · ${fmt(m.total)} owned` : ''}</div>
      ${isReward
        ? `<div class="k">level</div><div class="v">${m.level != null ? fmt(m.level) : '—'}</div>
           <div class="k">state</div><div class="v">${m.claimed ? 'Claimed' : 'Unclaimed'}</div>`
        : ''}
      ${sel
        ? `<div class="k">selected</div><div class="v"><b>${esc(sel.name)}</b>${
            sel.rarity ? ` · ${esc(sel.rarity)}` : ''
          }${sel.kind ? ` · ${esc(String(sel.kind).replace(/_/g, ' '))}` : ''}</div>`
        : ''}
    </div>
    ${m.styles && m.styles.length
      ? `<div class="kv" style="margin-top:8px">${m.styles
          .map((s) => `<div class="k">${esc(s.name)}</div><div class="v">${esc(s.value)}</div>`)
          .join('')}</div>`
      : ''}
    ${m.set ? `<p class="note" style="margin-top:10px">${esc(m.set)}</p>` : ''}
    ${m.description ? `<p class="note">${esc(m.description)}</p>` : ''}
    ${!isEdit && sel
      ? `<div class="row-actions" style="margin-top:10px"><button class="action" id="menu-add" data-name="${esc(sel.name)}" data-kind="${esc(sel.kind)}" data-rarity="${esc(sel.rarity)}">Add ${esc(sel.name)} to locker</button></div>`
      : ''}
  </div>`;
}

// The live menu card comes from doubloon-eye, so when there is no card the tab
// says why: the reader is off, or it is on and has not read a screen yet.
function eyeCardHtml(eye) {
  const read = eye.read;
  const last = read ? ` Last read ${ago(read.at)} (${fmt(read.ms)} ms).` : '';
  if (!eye.running) {
    return `<div class="card">
      <h2>Live screen reading is off <span class="note">doubloon-eye</span></h2>
      <p class="note">
        Locker, Edit Style and Battle Pass reward panels come from <b>doubloon-eye</b>, which is not
        running — so there is no live menu card.${last} Start it with
        <span class="note">doubloon-eye</span> and the card comes back.
        <b>Read screen</b> above still works on demand.
      </p>
    </div>`;
  }
  return `<div class="card">
    <h2>doubloon-eye <span class="note">running</span></h2>
    <p class="note">
      It reads your locker, Edit Style and Battle Pass reward panels once the screen holds still.${last || ' No screen has been read yet.'}
    </p>
  </div>`;
}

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

  const chest = r && r.chest;
  const chestMarks = chest
    ? `<span class="scan-box chest" style="${pixelBox(chest.box, r.frame)}" title="${esc(chest.text)}"></span>` +
      `<span class="scan-box roi" style="${normBox(chest.roi)}" title="Proposed chest region"></span>`
    : '';
  const quests = (r && r.quests) || [];
  const cosmetics = (r && r.cosmetics) || [];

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
          ? `<button class="action" data-use-pass="${esc(p.id)}" data-level="${p.level ?? ''}" data-target="${p.target ?? ''}" aria-label="Use ${esc(p.label)} ${values}">Use</button>`
          : `<span class="note">no pass id on this screen</span>`}
      </div>`;
    })
    .join('');

  const status = r
    ? `${fmt(r.ms)} ms · ${esc(r.source)} · ${fmt(r.frame.w)}×${fmt(r.frame.h)} · ${esc(r.language)}${r.note ? ' · ' + esc(r.note) : ''}`
    : '';
  const liveMenu = typeof state !== 'undefined' && state ? state.menu : null;
  const menu = (r && r.menu) || liveMenu;
  const menuCard = menu ? menuCardHtml(menu) : '';
  const eye = typeof state !== 'undefined' && state ? state.eye : null;
  const eyeCard = menu || !eye ? '' : eyeCardHtml(eye);

  return `
    <div class="card">
      <h2>Read the screen</h2>
      <p class="note" style="margin-bottom:12px">
        Press Read screen on a pass screen, a quest screen or your locker. Doubloon asks the
        game window for its own surface, so having this dashboard in front does not matter.
        It shows every line it recognized, groups quests, and offers cosmetic candidates —
        nothing is saved until you press <b>Use</b> or <b>Add selected</b>.
      </p>
      <div class="row-actions">
        <button class="action" id="scan-go" ${scanBusy ? 'disabled' : ''}>${scanBusy ? 'Reading…' : 'Read screen'}</button>
        <button class="action ghost" id="scan-copy" ${r && r.text ? '' : 'disabled'}>Copy text</button>
        <span class="scan-status">${status}</span>
      </div>
      ${r ? '' : '<div class="scan-empty">Nothing read yet. The first scan shows the captured frame with a box around every line it recognized.</div>'}
    </div>

    ${menuCard}
    ${eyeCard}

    <div class="card">
      <h2>Study mode <span class="note" id="study-state"></span></h2>
      <p class="note" style="margin-bottom:12px">
        Records only the Fortnite window — never the desktop. Every pass keeps its OCR
        lines, quests, cosmetics and chest location; a settled screen also saves its frame,
        under the
        Doubloon data folder (<span class="note">captures</span>), so a real session can be
        replayed while tuning the readers. Nothing is uploaded, and old frames are pruned
        to 1 GB.
      </p>
      <div class="row-actions">
        <label class="field" style="max-width:140px"><span>every</span>
          <select id="study-interval">
            <option value="3000">3 s</option>
            <option value="5000" selected>5 s</option>
            <option value="10000">10 s</option>
          </select>
        </label>
        <button class="action" id="study-start">Start studying</button>
        <button class="action ghost" id="study-stop">Stop</button>
        <button class="action ghost" id="study-once">Capture once</button>
      </div>
      <div class="kv" style="margin-top:12px">
        <div class="k">folder</div><div class="v" id="study-dir">—</div>
        <div class="k">recorded</div><div class="v" id="study-counts">—</div>
        <div class="k">last chest</div><div class="v" id="study-chest">—</div>
      </div>
      <p class="note" id="study-error" hidden></p>
    </div>

    ${chest
      ? `<div class="card">
          <h2>Chest pop-up found</h2>
          <p class="note" style="margin-bottom:12px">
            Read “${esc(chest.text)}” — ${fmt(chest.confidence)}% confident. Using it as the chest
            region makes the live counter watch this box, stored as a fraction of the client
            area so resolution and HUD-scale changes keep working.
          </p>
          <button class="action" data-use-roi="1">Use as chest region</button>
        </div>`
      : ''}

    ${quests.length
      ? `<div class="card">
          <h2>Quests on screen</h2>
          ${quests.map(questGroup).join('')}
          <p class="note">A snapshot of the quest screen you have open. Nothing is saved.</p>
        </div>`
      : ''}

    ${cosmetics.length
      ? `<div class="card">
          <h2>Cosmetics on screen</h2>
          <p class="note" style="margin-bottom:10px">
            Candidates from the locker screen you have open. Nothing is added until you choose it.
          </p>
          <div class="table-scroll"><table class="locker-table">
            <thead><tr><th></th><th>name</th><th>type</th><th>rarity</th><th class="num">confidence</th></tr></thead>
            <tbody>${cosmetics
              .map(
                (c, i) => `<tr>
                  <td><input type="checkbox" data-cos="${i}" checked aria-label="Add ${esc(c.name)}"></td>
                  <td><input type="text" class="cos-name" data-cos-name="${i}" value="${esc(c.name)}"
                    aria-label="Name for ${esc(c.name)}"></td>
                  <td>${esc(c.kind_label)}</td>
                  <td>${c.rarity ? esc(c.rarity) : '<span class="note">—</span>'}</td>
                  <td class="num">${fmt(c.confidence)}%</td>
                </tr>`,
              )
              .join('')}</tbody>
          </table></div>
          <div class="row-actions" style="margin-top:12px">
            <button class="action" id="scan-add-cos">Add selected to locker</button>
          </div>
        </div>`
      : ''}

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
            ${boxes}${chestMarks}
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
    if (e.target.closest('[data-use-roi]')) {
      const roi = scanResult?.chest?.roi;
      if (!roi) return;
      try {
        state = await post('/api/config', { ...state.config, roi });
        toast('Chest region saved — the live counter will read it.');
      } catch (err) {
        toast(err.message, true);
      }
      return;
    }

    if (e.target.closest('#study-start')) {
      const interval_ms = Number(document.getElementById('study-interval')?.value) || 5000;
      const button = e.target.closest('#study-start');
      button.disabled = true;
      try {
        const data = await post('/api/study/start', { interval_ms });
        studyState = data;
        paintStudy();
        toast(`Studying the game window every ${Math.round((data.interval_ms || interval_ms) / 1000)} s.`);
      } catch (err) {
        toast(err.message, true);
        button.disabled = false;
      }
      return;
    }
    if (e.target.closest('#study-stop')) {
      try {
        studyState = await post('/api/study/stop', {});
        paintStudy();
        toast('Study mode stopped. The captures stay on disk.');
      } catch (err) {
        toast(err.message, true);
      }
      return;
    }
    if (e.target.closest('#study-once')) {
      const button = e.target.closest('#study-once');
      button.disabled = true;
      try {
        studyState = await post('/api/study/once', {});
        paintStudy();
        toast(`Captured the game window · ${fmt(studyState.saved)} frames on disk.`);
      } catch (err) {
        toast(err.message, true);
      }
      button.disabled = false;
      return;
    }

    if (e.target.closest('#menu-add')) {
      const button = e.target.closest('#menu-add');
      button.disabled = true;
      const cell = (v) => {
        const s = String(v ?? '');
        return /[",\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s;
      };
      const csv =
        'name,type,rarity,source\n' +
        [button.dataset.name, button.dataset.kind, button.dataset.rarity, 'Menu scan']
          .map(cell)
          .join(',') +
        '\n';
      try {
        const res = await fetch(api('/api/locker/import'), {
          method: 'POST',
          headers: { 'Content-Type': 'text/plain; charset=utf-8' },
          body: csv,
        });
        const data = await res.json();
        if (!res.ok || data.ok === false) throw new Error(data.error || `HTTP ${res.status}`);
        locker = null;
        toast(`Added ${button.dataset.name} to your locker.`);
      } catch (err) {
        toast(err.message, true);
        button.disabled = false;
      }
      return;
    }

    if (e.target.closest('#scan-add-cos')) {
      // The name is editable: stylized fonts misread, and a corrected name is
      // worth more than a rejected candidate.
      const picked = $$('[data-cos]:checked')
        .map((el) => {
          const i = Number(el.dataset.cos);
          const c = (scanResult.cosmetics || [])[i] || {};
          const field = document.querySelector(`[data-cos-name="${i}"]`);
          return { ...c, name: (field?.value || c.name || '').trim() };
        })
        .filter((c) => c.name);
      if (!picked.length) {
        toast('Choose at least one cosmetic.', true);
        return;
      }
      const cell = (v) => {
        const s = String(v ?? '');
        return /[",\n]/.test(s) ? '"' + s.replace(/"/g, '""') + '"' : s;
      };
      const csv =
        'name,type,rarity,source\n' +
        picked.map((c) => [c.name, c.kind, c.rarity, 'Screen scan'].map(cell).join(',')).join('\n') +
        '\n';
      const button = e.target.closest('#scan-add-cos');
      button.disabled = true;
      try {
        const res = await fetch(api('/api/locker/import'), {
          method: 'POST',
          headers: { 'Content-Type': 'text/plain; charset=utf-8' },
          body: csv,
        });
        const data = await res.json();
        if (!res.ok || data.ok === false) throw new Error(data.error || `HTTP ${res.status}`);
        locker = null; // the Locker tab fetches the new rows on its next visit
        toast(`Added ${fmt(data.added)} cosmetic${data.added === 1 ? '' : 's'} to your locker.`);
      } catch (err) {
        toast(err.message, true);
        button.disabled = false;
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
  loadStudy();
  pollStudy();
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

window.DoubloonScan = { render: renderScan, bind: bindScan };
