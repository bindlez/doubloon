'use strict';

/* Doubloon's local season card. It is deliberately self-contained: no image
   library, no font fetch, no upload, no account. The canvas is the product;
   everything else is a small accessible wrapper around it. */

(function () {
  const WIDTH = 1200;
  const HEIGHT = 630;
  const GOLD = '#e8bd63';
  const GOLD_DIM = '#6b5425';
  const TEXT = '#f1ebdd';
  const MUTED = '#9aa5b5';
  const DIM = '#677386';
  const LINE = '#232d3e';

  let modal = null;
  let button = null;
  let opener = null;

  const number = (value) => {
    const n = Number(value);
    return Number.isFinite(n) ? n : 0;
  };

  const whole = (value) => number(value).toLocaleString('en-US', { maximumFractionDigits: 0 });

  const chanceLabel = (chance) => {
    if (!Number.isFinite(chance) || chance <= 0) return '—';
    const percent = chance * 100;
    if (percent < 0.0001) return '<0.0001%';
    if (percent < 0.01) return percent.toFixed(4) + '%';
    if (percent < 1) return percent.toFixed(2) + '%';
    return percent.toFixed(1) + '%';
  };

  const seasonDate = (state) => {
    const seconds = number(state && state.now) || Math.floor(Date.now() / 1000);
    return new Date(seconds * 1000)
      .toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' })
      .toUpperCase();
  };

  function cardData() {
    const source = (typeof state !== 'undefined' && state) || {};
    const totals = source.totals || {};
    const insights = source.insights || {};
    const odds = source.odds || {};
    const plan = source.plan || {};
    const season = source.season || {};
    const set = source.set || {};
    const rank = plan.rank || {};

    const chests = Math.max(0, number(totals.chests));
    const hasChests = chests > 0;
    const owned = !!odds.owned;
    const chance = Math.max(0, Math.min(1, number(odds.chance)));
    const rankTotal = Math.max(0, number(rank.total) || number(plan.tiers && plan.tiers.length));
    const rankClosed = Math.max(0, number(rank.closed));

    return {
      season: String(season.label || 'Treasure Hunters'),
      seasonEnd: String(season.end_label || ''),
      date: seasonDate(source),
      chests,
      hasChests,
      today: Math.max(0, number(insights.today)),
      week: Math.max(0, number(insights.week)),
      bestStreak: Math.max(0, number(insights.best_streak)),
      chance,
      chanceText: owned ? 'OWNED' : hasChests ? chanceLabel(chance) : '—',
      chanceNote: owned
        ? 'the lottery is closed'
        : hasChests
          ? 'chance so far · no progress bar'
          : 'NO BAR · NO CHEST TRIALS',
      tokenOdds: String(odds.token_one_in ? `1 in ${whole(odds.token_one_in)} per chest` : 'independent trials'),
      rankLabel: String(rank.label || (hasChests ? 'Dockhand' : '—')),
      rankClosed,
      rankTotal: rankTotal || 5,
      collectionOwned: Math.max(0, number(set.owned)),
      collectionTotal: Math.max(0, number(set.total)),
    };
  }

  function rounded(ctx, x, y, w, h, radius) {
    const r = Math.min(radius, w / 2, h / 2);
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.arcTo(x + w, y, x + w, y + h, r);
    ctx.arcTo(x + w, y + h, x, y + h, r);
    ctx.arcTo(x, y + h, x, y, r);
    ctx.arcTo(x, y, x + w, y, r);
    ctx.closePath();
  }

  function clip(ctx, text, maxWidth) {
    let value = String(text || '');
    if (ctx.measureText(value).width <= maxWidth) return value;
    while (value.length > 1 && ctx.measureText(value + '…').width > maxWidth) {
      value = value.slice(0, -1);
    }
    return value + '…';
  }

  function label(ctx, text, x, y, color = DIM, size = 10) {
    ctx.fillStyle = color;
    ctx.font = `600 ${size}px ui-monospace, "Cascadia Mono", Consolas, monospace`;
    ctx.fillText(String(text || '').toUpperCase(), x, y);
  }

  function drawCard(canvas, data) {
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    canvas.width = WIDTH;
    canvas.height = HEIGHT;

    // Full-bleed night sea. The card is intentionally darker than the
    // dashboard so it still reads as an object when posted beside a screenshot.
    const bg = ctx.createLinearGradient(0, 0, WIDTH, HEIGHT);
    bg.addColorStop(0, '#070910');
    bg.addColorStop(0.58, '#0a0e17');
    bg.addColorStop(1, '#121018');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, WIDTH, HEIGHT);

    const glow = ctx.createRadialGradient(930, 120, 0, 930, 120, 620);
    glow.addColorStop(0, 'rgba(232,189,99,.16)');
    glow.addColorStop(0.45, 'rgba(232,189,99,.035)');
    glow.addColorStop(1, 'rgba(232,189,99,0)');
    ctx.fillStyle = glow;
    ctx.fillRect(0, 0, WIDTH, HEIGHT);

    const sea = ctx.createRadialGradient(100, 620, 0, 100, 620, 560);
    sea.addColorStop(0, 'rgba(52,74,104,.18)');
    sea.addColorStop(1, 'rgba(52,74,104,0)');
    ctx.fillStyle = sea;
    ctx.fillRect(0, 0, WIDTH, HEIGHT);

    ctx.save();
    ctx.globalAlpha = 0.16;
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 1;
    for (let x = 44; x < WIDTH; x += 44) {
      ctx.beginPath();
      ctx.moveTo(x + 0.5, 0);
      ctx.lineTo(x + 0.5, HEIGHT);
      ctx.stroke();
    }
    for (let y = 44; y < HEIGHT; y += 44) {
      ctx.beginPath();
      ctx.moveTo(0, y + 0.5);
      ctx.lineTo(WIDTH, y + 0.5);
      ctx.stroke();
    }
    ctx.restore();

    // Inner rule keeps the card from feeling like a browser screenshot.
    rounded(ctx, 30, 30, WIDTH - 60, HEIGHT - 60, 24);
    ctx.strokeStyle = 'rgba(232,189,99,.18)';
    ctx.lineWidth = 1;
    ctx.stroke();

    const left = 64;
    const right = WIDTH - 64;
    const top = 62;

    // Brand mark.
    rounded(ctx, left, top, 54, 54, 14);
    ctx.fillStyle = 'rgba(232,189,99,.08)';
    ctx.fill();
    ctx.strokeStyle = GOLD_DIM;
    ctx.stroke();
    ctx.fillStyle = GOLD;
    ctx.font = '30px Georgia, "Times New Roman", serif';
    ctx.textAlign = 'center';
    ctx.fillText('◈', left + 27, top + 37);
    ctx.textAlign = 'left';

    ctx.fillStyle = TEXT;
    ctx.font = '600 23px Georgia, "Times New Roman", serif';
    ctx.fillText('Doubloon', left + 74, top + 24);
    ctx.font = '9px ui-monospace, "Cascadia Mono", Consolas, monospace';
    ctx.fillStyle = DIM;
    ctx.fillText('TREASURE INTELLIGENCE', left + 75, top + 43);

    ctx.textAlign = 'right';
    label(ctx, data.season, right, top + 15, GOLD, 11);
    label(ctx, `SEASON CARD · ${data.date}`, right, top + 35, DIM, 9);
    ctx.textAlign = 'left';

    ctx.strokeStyle = LINE;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(left, 146);
    ctx.lineTo(right, 146);
    ctx.stroke();

    // The personal total is the one number this card exists to keep.
    label(ctx, 'BATTLE ROYALE LEDGER', left, 188, GOLD, 10);
    if (data.hasChests) {
      ctx.fillStyle = TEXT;
      ctx.font = '600 104px Georgia, "Times New Roman", serif';
      const value = whole(data.chests);
      ctx.fillText(value, left, 304);
      const width = ctx.measureText(value).width;
      ctx.fillStyle = MUTED;
      ctx.font = '16px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
      ctx.fillText('personal chests', left + width + 16, 302);
      ctx.fillStyle = DIM;
      ctx.font = '12px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
      ctx.fillText(`${whole(data.today)} today · ${whole(data.week)} this week · ${whole(data.bestStreak)} best run`, left, 340);
    } else {
      ctx.fillStyle = TEXT;
      ctx.font = '600 48px Georgia, "Times New Roman", serif';
      ctx.fillText('First expedition', left, 282);
      ctx.fillStyle = MUTED;
      ctx.font = '15px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
      ctx.fillText('The ledger is waiting for its first chest.', left, 316);
      ctx.fillStyle = DIM;
      ctx.font = '12px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
      ctx.fillText('Open one chest and the record begins.', left, 342);
    }

    // Token orbit: a chance is not a progress bar, and the card says so.
    const cx = 974;
    const cy = 290;
    const radius = 78;
    ctx.textAlign = 'center';
    label(ctx, 'TOKEN CHANCE', cx, 188, GOLD, 10);
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, Math.PI * 2);
    ctx.strokeStyle = 'rgba(232,189,99,.16)';
    ctx.lineWidth = 9;
    ctx.stroke();

    const ringChance = data.chance > 0 ? data.chance : data.chanceText === 'OWNED' ? 1 : 0;
    if (ringChance > 0) {
      ctx.beginPath();
      ctx.arc(cx, cy, radius, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * Math.min(1, ringChance));
      ctx.strokeStyle = GOLD;
      ctx.lineWidth = 9;
      ctx.lineCap = 'round';
      ctx.stroke();
      ctx.lineCap = 'butt';
      if (ringChance < 1) {
        const dotX = cx + radius * Math.cos(-Math.PI / 2 + Math.PI * 2 * ringChance);
        const dotY = cy + radius * Math.sin(-Math.PI / 2 + Math.PI * 2 * ringChance);
        ctx.beginPath();
        ctx.arc(dotX, dotY, 5, 0, Math.PI * 2);
        ctx.fillStyle = GOLD;
        ctx.fill();
      }
    }

    ctx.fillStyle = data.chanceText === '—' ? MUTED : GOLD;
    ctx.font = data.chanceText === 'OWNED' ? '600 28px Georgia, "Times New Roman", serif' : '600 34px ui-monospace, "Cascadia Mono", Consolas, monospace';
    ctx.fillText(data.chanceText, cx, cy + 9);
    ctx.fillStyle = MUTED;
    ctx.font = '11px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
    const chanceSub = data.chanceText === 'OWNED'
      ? 'token in the hold'
      : data.hasChests
        ? 'chance so far'
        : 'unmeasured';
    ctx.fillText(chanceSub, cx, cy + 31);

    ctx.textAlign = 'right';
    label(ctx, data.chanceNote, right, 404, DIM, 9);
    label(ctx, data.tokenOdds, right, 422, DIM, 9);
    ctx.textAlign = 'left';

    // Four small facts. The rank is the season's only real ladder, so it gets
    // a seat here rather than a decorative stamp row.
    rounded(ctx, left, 440, right - left, 100, 14);
    ctx.fillStyle = 'rgba(20,27,41,.72)';
    ctx.fill();
    ctx.strokeStyle = LINE;
    ctx.lineWidth = 1;
    ctx.stroke();

    const columns = [
      ['TODAY', data.hasChests ? whole(data.today) : '—', 'personal chests'],
      ['THIS WEEK', data.hasChests ? whole(data.week) : '—', 'personal chests'],
      ['BEST RUN', data.hasChests ? whole(data.bestStreak) : '—', 'chests without a long gap'],
      ['VOYAGE RANK', data.rankLabel, `${data.rankClosed}/${data.rankTotal} tiers closed`],
    ];
    const colWidth = (right - left - 48) / 4;
    columns.forEach(([heading, value, note], index) => {
      const x = left + 24 + index * colWidth;
      label(ctx, heading, x, 468, DIM, 9);
      ctx.fillStyle = TEXT;
      ctx.font = index === 3 ? '600 22px Georgia, "Times New Roman", serif' : '600 27px Georgia, "Times New Roman", serif';
      ctx.fillText(clip(ctx, value, colWidth - 24), x, 500);
      ctx.fillStyle = MUTED;
      ctx.font = '10px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
      ctx.fillText(clip(ctx, note, colWidth - 24), x, 520);
    });

    ctx.strokeStyle = LINE;
    ctx.beginPath();
    ctx.moveTo(left, 574);
    ctx.lineTo(right, 574);
    ctx.stroke();

    ctx.fillStyle = MUTED;
    ctx.font = '11px ui-sans-serif, "Segoe UI", system-ui, sans-serif';
    const collection = data.collectionTotal > 0
      ? `${data.collectionOwned}/${data.collectionTotal} set treasures`
      : 'the set is waiting';
    ctx.fillText(clip(ctx, `${data.season} · ${collection}${data.seasonEnd ? ` · closes ${data.seasonEnd}` : ''}`, 700), left, 602);
    ctx.textAlign = 'right';
    label(ctx, 'LOCAL ONLY · NO ACCOUNT · NO CLOUD', right, 602, DIM, 9);
    ctx.textAlign = 'left';
  }

  function fallbackText(data) {
    const tokenLine = data.chanceText === 'OWNED' ? 'token owned'
      : data.chanceText === '—' ? 'token unmeasured' : `${data.chanceText} token chance`;
    if (!data.hasChests) {
      return `Doubloon · ${data.season} · first expedition · no personal battle royale chests yet · ${tokenLine} · ${data.rankLabel}.`;
    }
    return `Doubloon · ${data.season} · ${whole(data.chests)} personal battle royale chests · ${whole(data.today)} today · ${whole(data.week)} this week · ${tokenLine} · ${data.rankLabel}.`;
  }

  function render() {
    if (!modal) return null;
    const canvas = modal.querySelector('#share-canvas');
    const fallback = modal.querySelector('#share-fallback');
    if (!canvas) return null;
    const data = cardData();
    drawCard(canvas, data);
    if (fallback) fallback.textContent = fallbackText(data);
    return data;
  }

  function open() {
    if (!modal || !button) return;
    if (typeof state === 'undefined' || !state) {
      if (typeof toast === 'function') toast('The dashboard is still opening. Try Share again in a moment.', true);
      return;
    }
    opener = document.activeElement;
    modal.hidden = false;
    document.body.classList.add('share-open');
    button.setAttribute('aria-expanded', 'true');
    render();
    const close = modal.querySelector('[data-share-close]');
    if (close) close.focus();
  }

  function close() {
    if (!modal || modal.hidden) return;
    modal.hidden = true;
    document.body.classList.remove('share-open');
    button?.setAttribute('aria-expanded', 'false');
    if (opener && typeof opener.focus === 'function' && opener.isConnected) opener.focus();
    opener = null;
  }

  function download() {
    const canvas = modal?.querySelector('#share-canvas');
    if (!canvas) return;
    const finish = (url, revoke) => {
      const a = document.createElement('a');
      a.href = url;
      a.download = 'doubloon-season-card.png';
      a.rel = 'noopener';
      document.body.appendChild(a);
      a.click();
      a.remove();
      if (revoke) setTimeout(() => URL.revokeObjectURL(url), 1500);
    };
    if (canvas.toBlob) {
      canvas.toBlob((blob) => {
        if (!blob) {
          if (typeof toast === 'function') toast('The card could not be rendered as a PNG.', true);
          return;
        }
        finish(URL.createObjectURL(blob), true);
      }, 'image/png');
    } else {
      finish(canvas.toDataURL('image/png'), false);
    }
  }

  function init() {
    modal = document.getElementById('share-modal');
    button = document.getElementById('share-btn');
    if (!modal || !button) return;

    button.addEventListener('click', open);
    modal.addEventListener('click', (event) => {
      if (event.target === modal) close();
      if (event.target.closest('[data-share-close]')) close();
    });
    modal.querySelector('#share-download')?.addEventListener('click', download);
    document.addEventListener('keydown', (event) => {
      if (modal.hidden) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        close();
        return;
      }
      if (event.key !== 'Tab') return;
      const focusable = Array.from(modal.querySelectorAll('button:not([disabled]), [href], input:not([disabled]), [tabindex]:not([tabindex="-1"])'))
        .filter((node) => node.offsetParent !== null);
      if (!focusable.length) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    });
  }

  window.DoubloonShare = { open, close, render };

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();
