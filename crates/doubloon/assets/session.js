'use strict';

/* The Session tab: this session at a glance, the session history, the live
   pipeline and the ledger breakdown. Loaded after app.js; exposed as
   DoubloonSession so the tab table never depends on script order. */

/* ----------------------------------------------------------------- session */

function renderSession() {
  const t = state.totals;
  const otherReplay = Math.max(0, (t.replay_source || 0) - (t.replay || 0));
  const team = state.team || { observed: 0, players: [] };
  const teamCard = team.observed
    ? `<div class="card">
        <h2>Team chests <span class="note">observed</span></h2>
        <p class="note">Opened by squadmates the replay could see. This is a floor
        (<b>≥</b>), not a full team total, and is never added to your totals or
        token odds.</p>
        <table>
          <tr><th>player</th><th class="num">chests</th></tr>
          ${(team.players || []).map((x) => `<tr><td>${esc(x.player)}</td><td class="num">${fmt(x.chests)}</td></tr>`).join('')}
        </table>
      </div>`
    : '';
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
      <p class="note" style="margin-top:10px">Latest ${fmt(sessions.length)} of
      ${fmt(t.matches)} session(s), grouped from the ledger by match id. A rate needs five chests
      and ten minutes before it is shown; replay rows have no wall clock and are left out.</p>`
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

    ${teamCard}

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
      </table>
      <p class="note" style="margin-top:10px">
        Source in this goal table: ${fmt(t.ocr)} live · ${fmt(t.manual)} manual · ${fmt(t.replay)} replay.
        ${otherReplay ? `${fmt(otherReplay)} more replay chest${otherReplay === 1 ? '' : 's'} in Reload/Blitz are in History, outside this table. ` : ''}
        ${t.broken ? `Of these, ${fmt(t.broken)} were smashed and not searched; they are still in
        their type row above. ` : ''}The in-game quest counter only counts <i>searched</i> chests.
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


window.DoubloonSession = { render: renderSession, bind: bindSession };
