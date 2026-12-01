'use strict';

/* The Scan tab: whole-window OCR, pass readings, and the boxes over the frame.
   It loads after app.js and uses the dashboard's shared helpers (api, post,
   esc, fmt, toast, changePass, renderActive). Exposed as DoubloonScan so the
   tab table never depends on which script ran first. */

let scanResult = null;
let scanAt = 0;
let scanBusy = false;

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
          ? `<button class="action" data-use-pass="${esc(p.id)}" data-level="${p.level ?? ''}" data-target="${p.target ?? ''}" aria-label="Use ${esc(p.label)} ${values}">Use</button>`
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

window.DoubloonScan = { render: renderScan, bind: bindScan };
