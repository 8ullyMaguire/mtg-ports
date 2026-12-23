/* Embedded UI for port-p33-whatsinstandard (clean-room rotation timeline). */
(function () {
  'use strict';

  const timelineEl = document.getElementById('timeline');
  const statusLine = document.getElementById('status-line');
  const droppedList = document.getElementById('dropped-list');

  const bansList = document.getElementById('bans-list');
  const bansIntro = document.getElementById('bans-intro');

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function isoMs(value) {
    if (!value) return null;
    const text = value.endsWith('Z') ? value : value + 'Z';
    const ms = Date.parse(text);
    return Number.isNaN(ms) ? null : ms;
  }

  function setLabel(set) {
    if (set.name) return set.name;
    if (set.codename) return '"' + set.codename + '"';
    return '???';
  }

  function relativeEnter(set, nowMs) {
    const target = isoMs(set.enterDate && set.enterDate.exact);
    if (target === null) return '';
    const diff = target - nowMs;
    if (diff <= 0) return '';
    const hour = 3600000;
    const day = 86400000;
    if (diff < hour) return 'enters in ' + Math.max(1, Math.round(diff / 60000)) + ' min.';
    if (diff < day) return 'enters in ' + Math.max(1, Math.round(diff / hour)) + ' hr.';
    const days = diff / day;
    if (days < 7) {
      const n = Math.max(1, Math.round(days));
      return 'enters in ' + n + (n === 1 ? ' day' : ' days');
    }
    if (days < 30) return 'enters in ' + Math.max(1, Math.round(days / 7)) + ' wk.';
    if (days < 365) return 'enters in ' + Math.max(1, Math.round(days / 30)) + ' mo.';
    return 'enters in ' + Math.max(1, Math.round(days / 365)) + ' yr.';
  }

  function setLinks(set) {
    const links = el('div', 'set-links');
    const code = encodeURIComponent(set.code.toLowerCase());
    const scryfall = el('a', '', 'Scryfall ↗');
    scryfall.href = 'https://www.scryfall.com/sets/' + code + '?utm_source=whatsinstandard';
    scryfall.rel = 'noopener';
    scryfall.target = '_blank';
    const page = encodeURIComponent(set.name || set.codename || set.code).replace(/%20/g, ' ');
    const wiki = el('a', '', 'MTG Wiki ↗');
    wiki.href = 'https://mtg.wiki/page/' + page + '?utm_source=whatsinstandard';
    wiki.rel = 'noopener';
    wiki.target = '_blank';
    links.appendChild(scryfall);
    links.appendChild(wiki);
    return links;
  }

  function renderRound(round, nowMs) {
    const wrap = el('article', 'round');
    if (round.isDropped) wrap.classList.add('dropped');

    const listCol = el('div', 'round-list-col');
    const list = el('ul', 'round-sets');

    for (const set of round.sets) {
      const row = el('li', 'set-row');
      const enter = isoMs(set.enterDate && set.enterDate.exact);
      const upcoming = enter === null || enter > nowMs;
      if (upcoming) row.classList.add('upcoming');
      if (round.isDropped) row.classList.add('dropped');

      let summary;
      if (set.code) {
        const details = el('details', 'set-details');
        summary = el('summary', 'set-summary');
        details.appendChild(summary);
        details.appendChild(setLinks(set));
        row.appendChild(details);
      } else {
        summary = el('div', 'set-summary static');
        row.appendChild(summary);
      }

      summary.appendChild(el('span', 'set-name', setLabel(set)));
      if (upcoming) {
        summary.appendChild(el('small', 'enter-note', relativeEnter(set, nowMs) || 'enters soon'));
      } else if (set.code) {
        const badge = el('span', 'code-badge', set.code);
        badge.setAttribute('aria-label', 'Set code ' + set.code);
        summary.appendChild(badge);
      }
      list.appendChild(row);
    }

    listCol.appendChild(list);
    wrap.appendChild(listCol);

    const label = (round.isDropped ? 'Illegal since ' : 'Legal until ') + round.humanizedExitDate;

    const dateCol = el('div', 'round-date-col');
    dateCol.appendChild(el('div', 'bracket'));
    const dateBox = el('div', 'round-date');
    if (round.isDropped) dateBox.classList.add('dropped');
    dateBox.textContent = label;
    dateCol.appendChild(dateBox);
    wrap.appendChild(dateCol);

    const mobileDate = el('div', 'round-mobile-date');
    mobileDate.appendChild(el('div', 'bracket-h'));
    const mobileBox = el('div', 'round-date');
    if (round.isDropped) mobileBox.classList.add('dropped');
    mobileBox.textContent = label;
    mobileDate.appendChild(mobileBox);
    wrap.appendChild(mobileDate);

    return wrap;
  }

  function renderBans(bans) {
    bansList.replaceChildren();
    if (!bans || bans.length === 0) {
      bansIntro.hidden = true;
      bansList.appendChild(el('p', '', 'No cards are banned from Standard right now.'));
      return;
    }
    bansIntro.hidden = false;
    for (const ban of bans) {
      const card = el('article', 'ban-card');

      const img = document.createElement('img');
      img.className = 'ban-image';
      img.src = ban.cardImageUrl;
      img.alt = ban.cardName + ' from ' + ban.setCode;
      img.width = 672;
      img.height = 936;
      img.decoding = 'async';

      const fallback = el('div', 'ban-fallback', ban.cardName + ' (' + ban.setCode + ')');
      fallback.hidden = true;
      img.addEventListener('error', function () {
        img.hidden = true;
        fallback.hidden = false;
      });

      const body = el('div', 'ban-body');
      body.appendChild(el('p', 'ban-reason', ban.reason));

      const links = el('div', 'ban-links');
      const scryfall = el('a', 'button scryfall', 'Scryfall');
      scryfall.href =
        'https://scryfall.com/search?q=!' +
        encodeURIComponent('“' + ban.cardName + '”') +
        '%20set%3A' +
        encodeURIComponent(ban.setCode) +
        '&utm_source=whatsinstandard';
      scryfall.rel = 'noopener';
      scryfall.target = '_blank';
      const announcement = el('a', 'button', 'Announcement');
      announcement.href = ban.announcementUrl;
      announcement.rel = 'noopener';
      announcement.target = '_blank';
      links.appendChild(scryfall);
      links.appendChild(announcement);

      body.appendChild(links);
      card.appendChild(img);
      card.appendChild(fallback);
      card.appendChild(body);
      bansList.appendChild(card);
    }
  }

  function render(rotation) {
    const nowMs = typeof rotation.now === 'number' ? rotation.now : Date.now();
    timelineEl.replaceChildren();
    for (const round of rotation.rounds) {
      timelineEl.appendChild(renderRound(round, nowMs));
    }
    if (rotation.rounds.length === 0) {
      timelineEl.appendChild(el('p', 'muted', 'No Standard rounds are available in this snapshot.'));
    }

    droppedList.replaceChildren();
    if (rotation.recentlyDropped) {
      droppedList.appendChild(renderRound(rotation.recentlyDropped, nowMs));
    } else {
      droppedList.appendChild(el('p', 'muted', 'No recently dropped sets in this snapshot.'));
    }

    renderBans(rotation.bans);
    statusLine.classList.add('visually-hidden');
    statusLine.textContent = '';
  }

  function wireToggle(buttonId, panelId) {
    const button = document.getElementById(buttonId);
    const panel = document.getElementById(panelId);
    if (!button || !panel) return;
    button.addEventListener('click', function () {
      const open = panel.hidden;
      panel.hidden = !open;
      button.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
  }

  wireToggle('toggle-dropped', 'recently-dropped');
  wireToggle('toggle-changelog', 'format-changes');

  fetch('/api/rotation', { headers: { Accept: 'application/json' } })
    .then(function (r) {
      if (!r.ok) throw new Error('rotation HTTP ' + r.status);
      return r.json();
    })
    .then(function (rotation) {
      render(rotation);
    })
    .catch(function (err) {
      statusLine.classList.remove('visually-hidden');
      statusLine.textContent = 'Could not load Standard data: ' + err.message;
      timelineEl.replaceChildren(el('p', 'muted', 'Error loading rotation timeline.'));
    });
})();
