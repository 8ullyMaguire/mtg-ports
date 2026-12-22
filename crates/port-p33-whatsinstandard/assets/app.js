/* Embedded UI for port-p33-whatsinstandard (clean-room rotation timeline). */
(function () {
  'use strict';

  const timelineEl = document.getElementById('timeline');
  const statusLine = document.getElementById('status-line');
  const droppedList = document.getElementById('dropped-list');
  const droppedSection = document.getElementById('recently-dropped');
  const bansList = document.getElementById('bans-list');
  const bansIntro = document.getElementById('bans-intro');
  const attributionEl = document.getElementById('attribution');

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function setLabel(set) {
    if (set.name) return set.name;
    if (set.codename) return '"' + set.codename + '"';
    return '???';
  }

  function renderRound(round) {
    const wrap = el('article', 'round');
    const list = el('ul', 'round-sets');
    for (const set of round.sets) {
      const row = el('li', 'set-row');
      if (!set.enterDate.exact || !set.exitDate.exact) row.classList.add('upcoming');
      if (round.isDropped) row.classList.add('dropped');
      const left = el('div');
      const name = el('div', 'set-name', setLabel(set));
      if (set.code) name.appendChild(el('span', 'code-badge', set.code));
      left.appendChild(name);
      const enterText = set.enterDate.exact
        ? 'Enters ' + set.enterDate.exact.slice(0, 10)
        : 'Enters ' + set.enterDate.rough;
      const exitText = set.exitDate.exact
        ? 'exits ' + set.exitDate.exact.slice(0, 10)
        : 'exits ' + set.exitDate.rough;
      left.appendChild(el('div', 'set-meta', enterText + ' · ' + exitText));
      row.appendChild(left);
      row.appendChild(el('div', 'set-meta', set.code ? 'Standard set' : 'Uncodename set'));
      list.appendChild(row);
    }
    wrap.appendChild(list);
    const dateBox = el('div', 'round-date');
    if (round.isDropped) dateBox.classList.add('passed');
    dateBox.textContent = (round.isDropped ? 'Illegal since ' : 'Legal until ') + round.humanizedExitDate;
    dateBox.title = round.relativeExitDate || '';
    wrap.appendChild(dateBox);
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
      const title = el('h3', '', ban.cardName + ' (' + ban.setCode + ')');
      card.appendChild(title);
      card.appendChild(el('p', '', ban.reason));
      const link = el('a', '', 'Announcement');
      link.href = ban.announcementUrl;
      link.rel = 'noopener';
      link.target = '_blank';
      card.appendChild(link);
      bansList.appendChild(card);
    }
  }

  function render(rotation) {
    timelineEl.replaceChildren();
    for (const round of rotation.rounds) {
      timelineEl.appendChild(renderRound(round));
    }
    if (rotation.rounds.length === 0) {
      timelineEl.appendChild(el('p', 'muted', 'No Standard rounds are available in this snapshot.'));
    }
    droppedList.replaceChildren();
    if (rotation.recentlyDropped) {
      droppedList.appendChild(renderRound(rotation.recentlyDropped));
    } else {
      droppedList.appendChild(el('p', 'muted', 'No recently dropped sets in this snapshot.'));
    }
    renderBans(rotation.bans);
    const c = rotation.counts || {};
    statusLine.textContent =
      (c.standard || 0) + ' sets in Standard · next rotation ' +
      (rotation.rounds.length ? rotation.rounds[0].humanizedExitDate : 'unknown') +
      ' · ' + (c.bans_current || 0) + ' current bans';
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

  Promise.all([
    fetch('/api/rotation', { headers: { Accept: 'application/json' } }).then(function (r) {
      if (!r.ok) throw new Error('rotation HTTP ' + r.status);
      return r.json();
    }),
    fetch('/api/status', { headers: { Accept: 'application/json' } }).then(function (r) {
      if (!r.ok) throw new Error('status HTTP ' + r.status);
      return r.json();
    }),
  ])
    .then(function (results) {
      render(results[0]);
      if (attributionEl && results[1].attribution) {
        attributionEl.textContent = results[1].attribution;
      }
    })
    .catch(function (err) {
      statusLine.textContent = 'Could not load Standard data: ' + err.message;
      timelineEl.replaceChildren(el('p', 'muted', 'Error loading rotation timeline.'));
    });
})();
