// P24 MTG Analysis Suite local UI — clean-room, relative APIs, no external URLs.
// Shared room protocol actions used by this UI include INCREMENT_LIFE,
// DECREMENT_LIFE, SET_LIFE_REQUEST, RESET_GAME, SEAT_UPDATE, COUNTER, CHAT,
// DRAW, LOAD_DECK, SHUFFLE, PLAY_CARD, MOVE_CARD, TAP, UNTAP, ATTACK and NEXT_TURN.
(function () {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const state = {
    room: null,
    userId: ($('user-id') && $('user-id').value) || 'local',
    token: null,
    username: null,
    ws: null,
    wsRetries: 0,
    lastRoom: null
  };

  function esc(value) {
    return String(value == null ? '' : value)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;').replace(/'/g, '&#39;');
  }

  async function api(path, options) {
    const opts = Object.assign({ headers: {} }, options || {});
    if (opts.body && typeof opts.body !== 'string') {
      opts.headers['content-type'] = 'application/json';
      opts.body = JSON.stringify(opts.body);
    }
    const res = await fetch(path, opts);
    let data = null;
    try { data = await res.json(); } catch (_) { data = null; }
    if (!res.ok) {
      const err = new Error((data && (data.details || data.code)) || ('HTTP ' + res.status));
      err.status = res.status;
      err.code = data && data.code;
      throw err;
    }
    return data;
  }

  function status(text) {
    if ($('status')) $('status').textContent = text;
  }

  function setPresence(text) {
    if ($('presence')) $('presence').textContent = 'Presence: ' + text;
  }

  function currentSeat() {
    const sel = $('seat-select');
    return sel && sel.value ? Number(sel.value) : 0;
  }

  function shareUrl(room) {
    const code = room && (room.code || room.roomId);
    if (!code) return '';
    return location.origin + '/r/' + encodeURIComponent(code);
  }

  function updateChips() {
    const room = state.room;
    if ($('chip-room')) $('chip-room').textContent = room ? ('Room ' + (room.code || room.roomId) + ' · ' + room.kind) : 'No room';
    if ($('chip-seats')) $('chip-seats').textContent = room ? ((room.seats || []).length + '/' + room.max_seats + ' seats') : '0 seats';
    if ($('chip-log')) $('chip-log').textContent = room ? ((room.log_seq || 0) + ' events') : '0 events';
  }

  function connectedPresence(room) {
    const seats = (room && room.seats) || [];
    const specs = (room && room.spectators) || [];
    const online = seats.filter((s) => s.connected).length;
    const watching = specs.filter((s) => s.connected).length;
    return online + ' online · ' + watching + ' spectator' + (watching === 1 ? '' : 's');
  }

  function renderRoom(room) {
    if (!room) return;
    state.room = room;
    state.lastRoom = room.code || room.roomId;
    try { localStorage.setItem('p24.lastRoom', JSON.stringify({ code: state.lastRoom, userId: state.userId })); } catch (_) {}
    status('Room ' + (room.code || room.roomId) + ' (' + room.kind + ') — ' + (room.seats || []).length + '/' + room.max_seats + ' seats, turn ' + room.turn_seat + ', round ' + room.round);
    if ($('share-link')) $('share-link').value = shareUrl(room);
    if ($('spectator-link')) $('spectator-link').href = '/spectate/' + encodeURIComponent(room.code || room.roomId || '');
    if ($('turn-indicator')) $('turn-indicator').textContent = 'Turn: seat ' + room.turn_seat + ' · round ' + room.round + ' · resets ' + room.reset_count;
    if ($('chip-live')) $('chip-live').textContent = 'live · ' + connectedPresence(room);
    if (($('room-code')) && !$('room-code').value) $('room-code').value = room.code || room.roomId || '';

    const seats = room.seats || [];
    const seatsEl = $('seats');
    if (seatsEl) {
      seatsEl.innerHTML = seats.map((seat) => {
        const counters = Object.entries(seat.counters || {}).map(([k, v]) => '<li>' + esc(k) + ': ' + esc(v) + '</li>').join('');
        const statusText = seat.connected ? 'online' : 'disconnected';
        return '<article class="seat' + (seat.seat === room.turn_seat ? ' active' : '') + '" style="--seat-color:' + esc(seat.color) + '" data-seat="' + seat.seat + '">' +
          '<header class="seat-head"><h3>Seat ' + seat.seat + ' · ' + esc(seat.name) + '</h3>' +
          '<span class="seat-status' + (seat.connected ? ' online' : '') + '">' + statusText + '</span></header>' +
          '<p class="note">' + esc(seat.user_id) + '</p>' +
          '<div class="life-total" aria-label="Life total seat ' + seat.seat + '">' + seat.life + '</div>' +
          '<div class="life-controls">' +
          '<button type="button" data-life-seat="' + seat.seat + '" data-life-delta="1" aria-label="Increase life for seat ' + seat.seat + '">+</button>' +
          '<button type="button" data-life-seat="' + seat.seat + '" data-life-delta="-1" aria-label="Decrease life for seat ' + seat.seat + '">-</button>' +
          '</div>' +
          '<p class="note seat-counts">hand ' + seat.hand_count + ' · battlefield ' + seat.battlefield_count + ' · library ' + seat.library_count + '</p>' +
          '<ul class="counter-list">' + counters + '</ul>' +
          '</article>';
      }).join('') || '<p class="empty-state">No seats yet.</p>';
      seatsEl.querySelectorAll('[data-life-seat]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const seat = Number(btn.getAttribute('data-life-seat'));
          const delta = Number(btn.getAttribute('data-life-delta'));
          sendAction(delta > 0 ? 'INCREMENT_LIFE' : 'DECREMENT_LIFE', { seat: seat, delta: Math.abs(delta) });
        });
      });
    }
    const sel = $('seat-select');
    if (sel) {
      const prev = sel.value;
      sel.innerHTML = seats.map((s) => '<option value="' + s.seat + '">Seat ' + s.seat + ' — ' + esc(s.name) + ' (' + s.life + ')</option>').join('');
      if (prev && Array.from(sel.options).some((o) => o.value === prev)) sel.value = prev;
    }
    const lifeSel = $('set-life-seat');
    if (lifeSel) {
      const prev = lifeSel.value;
      lifeSel.innerHTML = seats.map((s) => '<option value="' + s.seat + '">Seat ' + s.seat + ' — ' + esc(s.name) + '</option>').join('');
      if (prev && Array.from(lifeSel.options).some((o) => o.value === prev)) lifeSel.value = prev;
    }
    setPresence(connectedPresence(room));
    updateChips();
    renderZones();
  }

  function mySeat() {
    const selected = currentSeat();
    if (selected) return selected;
    const seats = (state.room && state.room.seats) || [];
    const mine = seats.find((s) => s.user_id === state.userId);
    return mine ? mine.seat : 1;
  }

  function zoneButton(action, label, card, zone) {
    return '<button type="button" class="mini" data-card-action="' + action + '" data-card-id="' + card.id +
      '" data-card-name="' + esc(card.name) + '" data-card-zone="' + zone +
      '" aria-label="' + esc(label + ' ' + card.name) + '">' + esc(label) + '</button>';
  }

  function cardActionButtons(card, zone) {
    const buttons = [];
    if (zone === 'hand') {
      buttons.push(zoneButton('play', 'Play', card, zone));
      buttons.push(zoneButton('move-graveyard', 'To graveyard', card, zone));
      buttons.push(zoneButton('move-exile', 'To exile', card, zone));
    } else if (zone === 'battlefield') {
      buttons.push(zoneButton(card.tapped ? 'untap' : 'tap', card.tapped ? 'Untap' : 'Tap', card, zone));
      buttons.push(zoneButton('attack', 'Attack target', card, zone));
      buttons.push(zoneButton('move-hand', 'To hand', card, zone));
      buttons.push(zoneButton('move-graveyard', 'To graveyard', card, zone));
      buttons.push(zoneButton('move-exile', 'To exile', card, zone));
    } else if (zone === 'graveyard') {
      buttons.push(zoneButton('move-hand', 'To hand', card, zone));
      buttons.push(zoneButton('move-exile', 'To exile', card, zone));
    } else if (zone === 'exile') {
      buttons.push(zoneButton('move-hand', 'To hand', card, zone));
      buttons.push(zoneButton('move-graveyard', 'To graveyard', card, zone));
    }
    return buttons.join('');
  }

  function handleCardAction(btn, targetZone) {
    const action = btn.getAttribute('data-card-action');
    const cardId = Number(btn.getAttribute('data-card-id'));
    const cardName = btn.getAttribute('data-card-name');
    const seat = mySeat();
    if (action === 'play') { sendAction('PLAY_CARD', { seat: seat, card_id: cardId }); return; }
    if (action === 'tap') { sendAction('TAP', { seat: seat, card_id: cardId }); return; }
    if (action === 'untap') { sendAction('UNTAP', { seat: seat, card_id: cardId }); return; }
    if (action === 'attack') {
      const target = Number($('target-seat') && $('target-seat').value);
      if (!target) { status('Choose an attack target seat first.'); return; }
      sendAction('ATTACK', { seat: seat, card_id: cardId, card: cardName, target: target });
      return;
    }
    if (action.indexOf('move-') === 0) {
      const zone = action.slice(5);
      sendAction('MOVE_CARD', { seat: seat, card_id: cardId, card: cardName, zone: zone || targetZone });
    }
  }

  function renderZones() {
    if (!state.room) return;
    const seatNo = mySeat();
    const seat = (state.room.seats || []).find((s) => s.seat === seatNo) || (state.room.seats || [])[0];
    if (!seat) return;
    ['hand', 'battlefield', 'graveyard', 'exile'].forEach((zone) => {
      const el = $('zone-' + zone);
      if (!el) return;
      const cards = seat[zone] || [];
      el.innerHTML = cards.map((card) => {
        const cls = [card.tapped ? 'tapped' : '', card.attacking ? 'attacking' : ''].filter(Boolean).join(' ');
        const suffix = (card.tapped ? ' (tapped)' : '') + (card.attacking ? ' → seat ' + card.attacking_target : '');
        return '<li draggable="true" data-card-id="' + card.id + '" data-card-name="' + esc(card.name) +
          '" data-zone="' + zone + '" class="' + cls + '">' +
          '<span class="card-name">' + esc(card.name) + esc(suffix) + '</span>' +
          '<span class="card-buttons">' + cardActionButtons(card, zone) + '</span></li>';
      }).join('');
      el.querySelectorAll('li').forEach((li) => {
        li.addEventListener('dragstart', (ev) => {
          ev.dataTransfer.setData('text/plain', JSON.stringify({
            card_id: Number(li.getAttribute('data-card-id')),
            card: li.getAttribute('data-card-name'),
            from: li.getAttribute('data-zone')
          }));
        });
        li.addEventListener('click', (ev) => {
          if (ev.target && ev.target.closest && ev.target.closest('button')) return;
          const cardZone = li.getAttribute('data-zone');
          const cardId = Number(li.getAttribute('data-card-id'));
          if (cardZone === 'hand') sendAction('PLAY_CARD', { seat: mySeat(), card_id: cardId });
          else if (cardZone === 'battlefield') sendAction('TAP', { seat: mySeat(), card_id: cardId });
        });
      });
      el.querySelectorAll('[data-card-action]').forEach((btn) => {
        btn.addEventListener('click', (ev) => {
          ev.stopPropagation();
          handleCardAction(btn, zone);
        });
      });
    });
    document.querySelectorAll('[data-count-zone]').forEach((badge) => {
      const zone = badge.getAttribute('data-count-zone');
      badge.textContent = String(((seat && seat[zone]) || []).length);
    });
    document.querySelectorAll('.zone').forEach((zoneEl) => {
      if (zoneEl.dataset.wiredDrop) return;
      zoneEl.dataset.wiredDrop = '1';
      zoneEl.addEventListener('dragover', (ev) => ev.preventDefault());
      zoneEl.addEventListener('drop', (ev) => {
        ev.preventDefault();
        let payload = {};
        try { payload = JSON.parse(ev.dataTransfer.getData('text/plain') || '{}'); } catch (_) {}
        if (!payload.card_id && !payload.card) return;
        const rect = zoneEl.getBoundingClientRect();
        sendAction('MOVE_CARD', {
          seat: mySeat(),
          card_id: payload.card_id,
          card: payload.card,
          zone: zoneEl.getAttribute('data-zone'),
          x: Math.max(0, Math.round(ev.clientX - rect.left)),
          y: Math.max(0, Math.round(ev.clientY - rect.top))
        });
      });
    });
  }

  function renderLog(entries) {
    const el = $('game-log');
    if (!el) return;
    el.innerHTML = (entries || []).slice(-80).map((e) => {
      const payload = e.payload || {};
      let text = e.kind;
      if (e.kind === 'chat') text = (payload.name || 'player') + ': ' + (payload.text || '');
      else if (e.kind === 'life_changed') text = (payload.name || ('seat ' + payload.seat)) + ' life ' + payload.previous_life + ' → ' + payload.life;
      else if (e.kind === 'card_drawn') text = 'seat ' + payload.seat + ' drew ' + payload.card;
      else if (e.kind === 'card_played') text = 'seat ' + payload.seat + ' played ' + payload.card;
      else if (e.kind === 'card_moved') text = 'seat ' + payload.seat + ' moved ' + payload.card + ' to ' + payload.to;
      else if (e.kind === 'card_tapped') text = 'seat ' + payload.seat + ' tapped ' + payload.card + ' = ' + payload.tapped;
      else if (e.kind === 'card_attacked') text = 'seat ' + payload.seat + ' attacks with ' + payload.card + ' → seat ' + payload.target;
      else if (e.kind === 'counter_changed') text = 'seat ' + payload.seat + ' ' + payload.name + ' = ' + payload.value;
      else if (e.kind === 'seat_updated') text = 'seat ' + payload.seat + ' renamed to ' + payload.name + ' / ' + payload.color;
      else if (e.kind === 'turn_changed') text = 'turn → seat ' + payload.seat + ' (round ' + payload.round + ')';
      else if (e.kind === 'game_reset') text = 'game reset to ' + payload.starting_life + ' life';
      else if (e.kind === 'library_shuffled') text = 'seat ' + payload.seat + ' shuffled library (seed ' + payload.seed + ')';
      else if (e.kind === 'deck_loaded') text = 'seat ' + payload.seat + ' loaded deck ' + (payload.deck_id == null ? '' : payload.deck_id) + ' (' + payload.count + ' cards)';
      else if (e.kind === 'player_joined' || e.kind === 'player_left' || e.kind === 'player_reconnected') {
        text = e.kind.replace(/_/g, ' ') + (payload.name ? ' — ' + payload.name : '') + (payload.spectator ? ' (spectator)' : '');
      }
      return '<li data-seq="' + e.seq + '">' + esc(text) + '</li>';
    }).join('');
  }

  async function refreshLog() {
    if (!state.room) return;
    try {
      const log = await api('/api/rooms/' + encodeURIComponent(state.room.code || state.room.roomId) + '/log');
      renderLog(log.entries || log.events || []);
      if ($('chip-log')) $('chip-log').textContent = (log.total != null ? log.total : ((log.entries || []).length)) + ' events';
    } catch (_) {}
    refreshHistory();
  }

  async function refreshHistory() {
    if (!state.room) return;
    try {
      const code = encodeURIComponent(state.room.code || state.room.roomId);
      const history = await api('/api/rooms/' + code + '/history');
      if ($('history-summary')) {
        $('history-summary').textContent = 'History: ' + history.kind + ' · ' + history.total + ' events · ' + history.chats +
          ' chats · ' + history.resets + ' resets · round ' + history.round;
      }
    } catch (_) {}
  }

  function sendAction(type, fields) {
    if (!state.room) { status('Create or join a room first.'); return Promise.resolve(null); }
    const code = state.room.code || state.room.roomId;
    const body = Object.assign({ type: type, user_id: state.userId }, fields || {});
    if (type === 'SET_LIFE_REQUEST' && !body.value) body.type = 'SET_LIFE_REQUEST';
    return api('/api/rooms/' + encodeURIComponent(code) + '/action', { method: 'POST', body: body })
      .then((res) => {
        renderRoom(res.room);
        if (res.events) appendLocalEvents(res.events);
        refreshLog();
        return res;
      })
      .catch((err) => { status('Action error: ' + err.message); return null; });
  }

  function appendLocalEvents(events) {
    const el = $('game-log');
    if (!el) return;
    events.forEach((e) => {
      const li = document.createElement('li');
      li.dataset.seq = e.seq;
      li.textContent = e.kind + (e.payload ? ': ' + JSON.stringify(e.payload) : '');
      el.appendChild(li);
    });
  }

  // Create / join / leave / reset / share
  async function createRoom() {
    try {
      const body = {
        code: $('room-code').value.trim() || null,
        name: $('room-name').value.trim() || null,
        kind: $('room-kind').value,
        password: $('room-password').value || null,
        max_seats: Number($('max-seats').value) || null,
        starting_life: Number($('starting-life').value) || 20,
        self_play: $('self-play').checked,
        user_id: state.userId,
        host_name: $('player-name').value.trim() || null
      };
      const room = await api('/api/rooms', { method: 'POST', body: body });
      renderRoom(room);
      connectWs(room.code);
      status('Created room ' + room.code + '. Share link ready.');
      refreshLog();
    } catch (err) { status('Create error: ' + err.message); }
  }

  async function joinRoom(codeArg) {
    const code = (codeArg || $('room-code').value || '').trim().toUpperCase();
    if (!code) { status('Enter a room code to join.'); return; }
    try {
      const joined = await api('/api/rooms/' + encodeURIComponent(code) + '/join', {
        method: 'POST',
        body: {
          user_id: state.userId,
          name: $('player-name').value.trim() || null,
          life: Number($('starting-life').value) || 20,
          password: $('room-password').value || null
        }
      });
      renderRoom(joined.room);
      connectWs(code);
      status('Joined room ' + code + ' as seat ' + (joined.seat == null ? 'spectator' : joined.seat) + (joined.reconnect ? ' (reconnected)' : ''));
      refreshLog();
    } catch (err) { status('Join error: ' + err.message); }
  }

  async function joinSpectator() {
    const code = (state.room && (state.room.code || state.room.roomId)) || ($('room-code').value || '').trim().toUpperCase();
    if (!code) { status('Create or join a room before spectating.'); return; }
    const attempt = async (userId) => {
      const joined = await api('/api/rooms/' + encodeURIComponent(code) + '/join', {
        method: 'POST',
        body: {
          user_id: userId,
          name: $('player-name').value.trim() || null,
          spectator: true,
          password: $('room-password').value || null
        }
      });
      return joined;
    };
    try {
      let joined;
      try {
        joined = await attempt(state.userId);
      } catch (err) {
        if (err.code === 'USER_EXISTS') {
          const alt = state.userId + '-spectator' + Math.floor(Math.random() * 9000 + 1000);
          joined = await attempt(alt);
        } else {
          throw err;
        }
      }
      renderRoom(joined.room);
      status('Spectating room ' + code + (joined.reconnect ? ' (reconnected)' : '') + ' — read-only overview.');
      refreshLog();
    } catch (err) { status('Spectator error: ' + err.message); }
  }

  async function leaveRoom() {
    if (!state.room) return;
    const code = state.room.code || state.room.roomId;
    try {
      await api('/api/rooms/' + encodeURIComponent(code) + '/leave', {
        method: 'POST', body: { user_id: state.userId, seat: currentSeat() || null }
      });
      status('Left room ' + code);
      refreshLobby();
    } catch (err) { status('Leave error: ' + err.message); }
  }

  function connectWs(initialCode) {
    if (state.ws && (state.ws.readyState === WebSocket.OPEN || state.ws.readyState === WebSocket.CONNECTING)) {
      const code = initialCode || (state.room && (state.room.code || state.room.roomId));
      if (state.ws.readyState === WebSocket.OPEN && code) {
        state.ws.send(JSON.stringify({
          type: 'JOIN_ROOM_REQUEST',
          roomId: code,
          userId: state.userId,
          name: $('player-name').value.trim() || null,
          life: Number($('starting-life').value) || 20,
          password: $('room-password').value || null
        }));
      }
      return;
    }
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(proto + '//' + location.host + '/ws');
    state.ws = ws;
    ws.onopen = () => {
      state.wsRetries = 0;
      if ($('presence')) $('presence').textContent = 'Presence: connected';
      if ($('chip-live') && !state.room) $('chip-live').textContent = 'live · idle';
      if ($('status') && $('status').textContent === 'Not connected.') {
        status('WebSocket connected — create or join a room.');
      }
      const code = initialCode || (state.room && (state.room.code || state.room.roomId));
      if (code) {
        ws.send(JSON.stringify({
          type: 'JOIN_ROOM_REQUEST',
          roomId: code,
          userId: state.userId,
          name: $('player-name').value.trim() || null,
          life: Number($('starting-life').value) || 20,
          password: $('room-password').value || null
        }));
      } else {
        ws.send(JSON.stringify({ type: 'LIST_ROOMS_REQUEST' }));
      }
    };
    ws.onmessage = (event) => {
      let msg = null;
      try { msg = JSON.parse(event.data); } catch (_) { return; }
      if (!msg) return;
      if (msg.type === 'LIST_ROOMS_SUCCESS') renderLobby(msg.rooms || []);
      else if (msg.type === 'JOIN_ROOM_SUCCESS') {
        if (msg.room) renderRoom(msg.room);
        status('Synced room ' + msg.roomId + ' live.');
      } else if (msg.type === 'UPDATE_USERS') {
        if (msg.room) {
          renderRoom(msg.room);
          if (msg.room.code === (state.room && state.room.code)) refreshLog();
        }
      } else if (msg.type === 'WS_ERROR') {
        status('Room error: ' + msg.error);
      }
    };
    ws.onclose = () => {
      if ($('presence')) $('presence').textContent = 'Presence: reconnecting…';
      if (state.wsRetries < 5) {
        state.wsRetries += 1;
        setTimeout(() => {
          state.ws = null;
          connectWs(state.room ? (state.room.code || state.room.roomId) : undefined);
        }, 2000);
      }
    };
    ws.onerror = () => {};
  }

  function renderLobby(rooms) {
    const el = $('lobby-list');
    if (!el) return;
    el.innerHTML = (rooms || []).map((r) => {
      const code = r.roomId || r.code;
      const share = r.sharePath || ('/r/' + code);
      return '<li class="lobby-item"><div><strong>' + esc(r.name || code) + '</strong> (' + esc(code) + ') — ' + esc(r.kind) +
        ' · seats ' + r.seatCount + '/' + r.maxSeats + ' · online ' + r.userCount +
        ' · spectators ' + (r.spectatorCount || 0) +
        (r.isPrivate ? ' · password' : '') + (r.full ? ' · full' : '') + (r.selfPlay ? ' · self-play' : '') +
        '<br><a href="' + esc(share) + '">' + esc(share) + '</a></div>' +
        '<div class="item-actions"><button type="button" class="secondary" data-join-code="' + esc(code) + '"' + (r.full ? ' disabled' : '') +
        ' aria-label="Join room ' + esc(code) + '">Join</button>' +
        '<button type="button" class="secondary" data-spec-code="' + esc(code) + '" aria-label="Spectate room ' + esc(code) + '">Spectate</button></div></li>';
    }).join('') || '<li class="empty-state">No hosted games yet.</li>';
    document.querySelectorAll('[data-join-code]').forEach((btn) => {
      btn.addEventListener('click', () => { if ($('room-code')) $('room-code').value = btn.getAttribute('data-join-code'); joinRoom(); });
    });
    document.querySelectorAll('[data-spec-code]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const code = btn.getAttribute('data-spec-code');
        if ($('room-code')) $('room-code').value = code;
        joinSpectator();
      });
    });
  }

  async function refreshLobby() {
    try {
      const rooms = await api('/api/rooms');
      renderLobby(rooms.rooms || []);
    } catch (err) { status('Lobby error: ' + err.message); }
  }

  async function searchCards(query, targetId) {
    const el = $(targetId || 'card-results');
    try {
      const res = await api('/api/cards/search?query=' + encodeURIComponent(query));
      if (el) el.innerHTML = (res.cards || []).map((c) =>
        '<li><strong>' + esc(c.name) + '</strong> — ' + esc(c.type_line) + ' · ' + esc(c.set) + ' #' + esc(c.collector_number) +
        (c.image_url ? ' <a href="' + esc(c.image_url) + '" target="_blank" rel="noopener">local image</a>' : ' · no local art') + '</li>'
      ).join('') || '<li>No cards matched.</li>';
      if (targetId !== 'builder-results' && res.cards && res.cards[0]) {
        showLocalImage(res.cards[0]);
      }
    } catch (err) {
      if (el) el.innerHTML = '<li>Search error: ' + esc(err.message) + '</li>';
    }
  }

  function showLocalImage(card) {
    const img = $('card-image');
    const note = $('image-note');
    if (!img) return;
    if (card.image_url) {
      img.src = card.image_url;
      img.alt = 'Local card image for ' + card.name;
      img.hidden = false;
      if (note) note.textContent = 'Local card image source: ' + card.image_url + ' (never fetched remotely).';
    } else {
      img.hidden = true;
      img.removeAttribute('src');
      if (note) note.textContent = 'No local image imported for ' + card.name + '; remote fetch disabled.';
    }
  }

  async function refreshDecks() {
    const el = $('deck-list');
    try {
      const path = state.username ? '/api/users/' + encodeURIComponent(state.username) + '/decks' : '/api/decks';
      const res = await api(path);
      if (el) el.innerHTML = (res.decks || []).map((d) =>
        '<li class="deck-item"><div><strong>#' + d.id + ' ' + esc(d.name) + '</strong> — ' + d.total_cards + ' cards' +
        (d.main_count != null ? ' (' + d.main_count + ' main, ' + d.sideboard_count + ' sideboard)' : '') +
        (d.user ? ' · ' + esc(d.user) : '') + '</div>' +
        '<div class="item-actions">' +
        '<button type="button" class="secondary" data-load-deck-id="' + d.id + '" aria-label="Load deck ' + esc(d.name) + ' in seat">Load in seat</button>' +
        '<button type="button" class="secondary" data-view-deck-id="' + d.id + '" aria-label="View deck ' + esc(d.name) + '">View</button>' +
        '<button type="button" class="secondary danger-outline" data-delete-deck-id="' + d.id + '" aria-label="Delete deck ' + esc(d.name) + '">Delete</button>' +
        '</div></li>'
      ).join('') || '<li class="empty-state">No decks yet.</li>';
      const pick = $('deck-pick');
      if (pick) {
        const prev = pick.value;
        pick.innerHTML = (res.decks || []).map((d) => '<option value="' + d.id + '">#' + d.id + ' ' + esc(d.name) + ' (' + d.total_cards + ')</option>').join('');
        if (prev && Array.from(pick.options).some((o) => o.value === prev)) pick.value = prev;
      }
      document.querySelectorAll('[data-load-deck-id]').forEach((btn) => {
        btn.addEventListener('click', () => sendAction('LOAD_DECK', { seat: mySeat(), deck_id: Number(btn.getAttribute('data-load-deck-id')), seed: 42 }));
      });
      document.querySelectorAll('[data-view-deck-id]').forEach((btn) => {
        btn.addEventListener('click', () => viewDeck(Number(btn.getAttribute('data-view-deck-id'))));
      });
      document.querySelectorAll('[data-delete-deck-id]').forEach((btn) => {
        btn.addEventListener('click', () => deleteDeck(Number(btn.getAttribute('data-delete-deck-id'))));
      });
    } catch (err) { if (el) el.innerHTML = '<li>Deck error: ' + esc(err.message) + '</li>'; }
  }

  async function viewDeck(id) {
    const wrap = $('deck-detail');
    if (!wrap) return;
    try {
      const deck = await api('/api/decks/' + id);
      const cards = deck.cards || [];
      const rows = cards.map((c) =>
        '<tr><td>' + esc(c.qty) + '</td><td>' + esc(c.name) + '</td><td>' + esc(c.section || 'main') + '</td><td>' +
        esc([c.set_code, c.collector_number].filter(Boolean).join(' ') || '—') + '</td></tr>'
      ).join('');
      wrap.innerHTML = '<p><strong>#' + deck.id + ' ' + esc(deck.name) + '</strong> · ' + deck.total_cards + ' cards (' +
        deck.main_count + ' main, ' + deck.sideboard_count + ' sideboard' + (deck.commander_count ? ', ' + deck.commander_count + ' commander' : '') + ')' +
        (deck.shuffle_seed != null ? ' · shuffle seed ' + esc(deck.shuffle_seed) : '') + '</p>' +
        (deck.unresolved && deck.unresolved.length ? '<p class="note">Unresolved: ' + esc(deck.unresolved.join(', ')) + '</p>' : '') +
        '<div class="table-wrap" tabindex="0" role="region" aria-label="Deck cards table"><table><caption>Cards in ' + esc(deck.name) + '</caption>' +
        '<thead><tr><th scope="col">Qty</th><th scope="col">Card</th><th scope="col">Section</th><th scope="col">Set / number</th></tr></thead>' +
        '<tbody>' + (rows || '<tr><td colspan="4">No cards in this deck.</td></tr>') + '</tbody></table></div>';
    } catch (err) {
      wrap.innerHTML = '<p class="status">Deck error: ' + esc(err.message) + '</p>';
    }
  }

  async function deleteDeck(id) {
    try {
      await api('/api/decks/' + id, { method: 'DELETE' });
      status('Deleted deck #' + id + '.');
      refreshDecks();
    } catch (err) { status('Delete deck error: ' + err.message); }
  }

  async function saveDeck() {
    const text = $('deck-text').value;
    const name = $('deck-name').value.trim() || 'Untitled Deck';
    if (!text.trim()) { status('Paste a deck list first.'); return; }
    try {
      const res = await api('/api/decks', { method: 'POST', body: { name: name, text: text, username: state.username || null } });
      status('Saved deck #' + res.id + ' (' + res.total_cards + ' cards' + ((res.unresolved || []).length ? ', unresolved: ' + res.unresolved.join(', ') : '') + ')');
      refreshDecks();
    } catch (err) { status('Save deck error: ' + err.message); }
  }

  async function resolveCatalog() {
    try {
      const stats = await api('/api/stats');
      if ($('chip-cards')) $('chip-cards').textContent = stats.cards + ' cards · ' + stats.sets + ' sets';
      if ($('chip-decks')) $('chip-decks').textContent = stats.decks + ' decks';
    } catch (_) {}
    try {
      const sets = await api('/api/sets');
      const el = $('sets-list');
      if (el) {
        el.innerHTML = (sets.sets || []).map((s) =>
          '<li><button type="button" class="secondary set-button" data-set-code="' + esc(s.code) + '" aria-label="Search cards in set ' + esc(s.code) + '">' +
          '<strong>' + esc(s.code) + '</strong> · ' + esc(s.name || '') + ' (' + (s.card_count != null ? s.card_count : s.cards || 0) + ')</button></li>'
        ).join('') || '<li class="empty-state">No sets in the fixture catalogue.</li>';
        el.querySelectorAll('[data-set-code]').forEach((btn) => {
          btn.addEventListener('click', () => {
            const code = btn.getAttribute('data-set-code');
            if ($('builder-query')) $('builder-query').value = 'set:' + code;
            searchCards('set:' + code, 'builder-results');
          });
        });
      }
    } catch (_) {}
  }

  async function refreshImages(skipStatus) {
    const el = $('image-list');
    try {
      const res = await api('/api/images');
      if (el) {
        el.innerHTML = (res.images || []).map((img) =>
          '<li class="image-item"><img src="' + esc(img.image_url) + '" alt="Local card image for ' + esc(img.name) + '" loading="lazy">' +
          '<div><strong>' + esc(img.name) + '</strong><br><span class="note">' + esc(img.path) + ' · ' + img.bytes + ' bytes</span><br>' +
          '<a href="' + esc(img.image_url) + '" target="_blank" rel="noopener">Open local image</a></div></li>'
        ).join('') || '<li class="empty-state">No local images imported yet.</li>';
      }
      if ($('image-import-status') && !skipStatus) {
        $('image-import-status').textContent = (res.total || 0) + ' local image(s) · ' + res.source_mode + ' · remote fetch disabled';
      }
    } catch (err) { if ($('image-import-status')) $('image-import-status').textContent = 'Image list error: ' + err.message; }
  }

  async function importImage() {
    const name = ($('image-name') && $('image-name').value.trim()) || '';
    const file = $('image-file') && $('image-file').files && $('image-file').files[0];
    const out = $('image-import-status');
    if (!name) { if (out) out.textContent = 'Enter a card name for the local image.'; return; }
    if (!file) { if (out) out.textContent = 'Choose a local SVG/PNG/JPG/WEBP/GIF file.'; return; }
    if (file.size > 4 * 1024 * 1024) { if (out) out.textContent = 'Image file must be at most 4 MiB.'; return; }
    try {
      const dataUrl = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = () => reject(new Error('could not read local file'));
        reader.readAsDataURL(file);
      });
      const base64 = dataUrl.indexOf(',') >= 0 ? dataUrl.slice(dataUrl.indexOf(',') + 1) : dataUrl;
      const res = await api('/api/images', { method: 'POST', body: { name: name, filename: file.name, content_base64: base64 } });
      await refreshImages(true);
      if (out) out.textContent = 'Imported ' + res.name + ' -> ' + res.image_url + ' (' + res.bytes + ' bytes, local only · remote fetch disabled).';
      showLocalImage({ name: res.name, image_url: res.image_url });
      if ($('card-query')) searchCards($('card-query').value, 'card-results');
    } catch (err) { if (out) out.textContent = 'Image import error: ' + err.message; }
  }

  async function parseDeck() {
    const text = ($('parse-text') && $('parse-text').value) || '';
    const out = $('parse-status');
    if (!text.trim()) { if (out) out.textContent = 'Paste a deck list to parse.'; return; }
    try {
      const res = await api('/api/deck/parse', { method: 'POST', body: { text: text } });
      if (out) {
        out.textContent = 'Parsed ' + res.total_cards + ' cards (' + res.main_count + ' main, ' + res.sideboard_count +
          ' sideboard' + (res.commander_count ? ', ' + res.commander_count + ' commander' : '') + ')' +
          ((res.unresolved || []).length ? ' · unresolved: ' + res.unresolved.join(', ') : ' · no unresolved cards');
      }
    } catch (err) { if (out) out.textContent = 'Parse error: ' + err.message; }
  }

  async function useSampleDeck() {
    try {
      const res = await fetch('/api/sample-deck');
      const text = await res.text();
      if ($('parse-text')) $('parse-text').value = text;
      if ($('deck-text')) $('deck-text').value = text;
      if ($('parse-status')) $('parse-status').textContent = 'Loaded the committed sample deck fixture.';
    } catch (err) { if ($('parse-status')) $('parse-status').textContent = 'Sample deck error: ' + err.message; }
  }

  async function registerUser() {
    try {
      const res = await api('/api/accounts/register', { method: 'POST', body: {
        username: $('account-username').value.trim(), password: $('account-password').value
      }});
      state.token = res.token;
      state.username = res.username;
      if ($('account-status')) $('account-status').textContent = 'Registered and signed in as ' + res.username + ' (local session).';
      try { localStorage.setItem('p24.token', res.token); localStorage.setItem('p24.username', res.username); } catch (_) {}
      refreshDecks();
    } catch (err) { if ($('account-status')) $('account-status').textContent = 'Register error: ' + err.message; }
  }

  async function loginUser() {
    try {
      const res = await api('/api/accounts/login', { method: 'POST', body: {
        username: $('account-username').value.trim(), password: $('account-password').value
      }});
      state.token = res.token;
      state.username = res.username;
      if ($('account-status')) $('account-status').textContent = 'Signed in as ' + res.username + ' (local session).';
      try { localStorage.setItem('p24.token', res.token); localStorage.setItem('p24.username', res.username); } catch (_) {}
      refreshDecks();
    } catch (err) { if ($('account-status')) $('account-status').textContent = 'Login error: ' + err.message; }
  }

  function logoutUser() {
    state.token = null;
    state.username = null;
    try { localStorage.removeItem('p24.token'); localStorage.removeItem('p24.username'); } catch (_) {}
    if ($('account-status')) $('account-status').textContent = 'Signed out of the local session.';
    if ($('account-password')) $('account-password').value = '';
    refreshDecks();
  }

  function wire() {
    if (!document.body) return;
    const on = (id, ev, fn) => { const el = $(id); if (el) el.addEventListener(ev, fn); };
    on('room-form', 'submit', (ev) => { ev.preventDefault(); createRoom(); });
    on('join-room', 'click', () => joinRoom());
    on('join-spectator', 'click', joinSpectator);
    on('leave-room', 'click', leaveRoom);
    on('reset-game', 'click', () => sendAction('RESET_GAME', {}));
    on('refresh-rooms', 'click', refreshLobby);
    on('copy-share', 'click', () => {
      const input = $('share-link');
      if (input && input.value) {
        input.select();
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(input.value).then(() => status('Share link copied: ' + input.value)).catch(() => status('Share link: ' + input.value));
        } else {
          try { document.execCommand('copy'); } catch (_) {}
          status('Share link copied: ' + input.value);
        }
      }
    });
    on('next-turn', 'click', () => sendAction('NEXT_TURN', {}));
    on('set-life-form', 'submit', (ev) => {
      ev.preventDefault();
      const seat = Number(($('set-life-seat') && $('set-life-seat').value) || 0);
      const value = Number($('set-life-value') && $('set-life-value').value);
      if (!seat || !Number.isFinite(value)) { status('Choose a seat and numeric life total.'); return; }
      sendAction('SET_LIFE_REQUEST', { seat: seat, value: value });
    });
    on('seat-form', 'submit', (ev) => {
      ev.preventDefault();
      const fields = { seat: currentSeat() };
      if ($('seat-name').value.trim()) fields.name = $('seat-name').value.trim();
      if ($('seat-color').value.trim()) fields.color = $('seat-color').value.trim();
      if (!fields.name && !fields.color) { status('Enter a player name or colour to update the seat.'); return; }
      sendAction('SEAT_UPDATE', fields);
    });
    on('add-counter', 'click', () => sendAction('COUNTER', { seat: currentSeat() || 1, name: $('counter-name').value.trim(), delta: Number($('counter-delta').value) || 1 }));
    on('remove-counter', 'click', () => sendAction('COUNTER', { seat: currentSeat() || 1, name: $('counter-name').value.trim(), delta: -(Math.abs(Number($('counter-delta').value) || 1)) }));
    on('deck-search-form', 'submit', (ev) => { ev.preventDefault(); searchCards($('card-query').value, 'card-results'); });
    on('builder-search-form', 'submit', (ev) => { ev.preventDefault(); searchCards($('builder-query').value, 'builder-results'); });
    on('load-deck', 'click', () => {
      const pick = $('deck-pick');
      sendAction('LOAD_DECK', { seat: mySeat(), deck_id: Number(pick && pick.value) || 1, seed: 42 });
    });
    on('shuffle-seat', 'click', () => sendAction('SHUFFLE', { seat: mySeat(), seed: Math.floor(Math.random() * 100000) }));
    on('draw-card', 'click', () => sendAction('DRAW', { seat: mySeat(), n: 1 }));
    on('chat-form', 'submit', (ev) => { ev.preventDefault(); const text = $('chat-text').value.trim(); if (text) { sendAction('CHAT', { seat: mySeat(), text: text }); $('chat-text').value = ''; } });
    on('save-deck', 'click', saveDeck);
    on('parse-form', 'submit', (ev) => { ev.preventDefault(); parseDeck(); });
    on('use-sample-deck', 'click', useSampleDeck);
    on('register-user', 'click', registerUser);
    on('login-user', 'click', loginUser);
    on('logout-user', 'click', logoutUser);
    on('refresh-decks', 'click', refreshDecks);
    on('refresh-log', 'click', refreshLog);
    on('self-play-button', 'click', async () => {
      try {
        const room = await api('/api/rooms', { method: 'POST', body: {
          name: 'Debug', kind: 'mtgnode', self_play: true, max_seats: 2, starting_life: 20, user_id: state.userId
        }});
        renderRoom(room);
        connectWs(room.code);
        status('Self-play/debug room ' + room.code + ' ready (two mirrored seats).');
        refreshLog();
      } catch (err) { status('Self-play error: ' + err.message); }
    });
    on('import-image', 'click', importImage);
    on('refresh-images', 'click', refreshImages);
    on('seat-select', 'change', renderZones);
    on('user-id', 'change', () => { state.userId = $('user-id').value.trim() || 'local'; });

    // Deep links: /r/CODE, /room/CODE, /spectate/CODE, /playground/CODE.
    const path = location.pathname;
    let deepCode = null;
    let spectator = false;
    const m = path.match(/^\/(?:r|room)\/([A-Za-z0-9_-]+)$/);
    const sp = path.match(/^\/spectate\/([A-Za-z0-9_-]+)$/);
    const pg = path.match(/^\/playground\/([A-Za-z0-9_-]+)$/);
    if (m) deepCode = m[1].toUpperCase();
    if (sp) { deepCode = sp[1].toUpperCase(); spectator = true; }
    if (pg) deepCode = pg[1].toUpperCase();
    if (deepCode) {
      if ($('room-code')) $('room-code').value = deepCode;
      if (spectator) {
        api('/api/rooms/' + encodeURIComponent(deepCode)).then((room) => {
          renderRoom(room);
          status('Spectator view for room ' + deepCode + ' — read-only seat overview.');
          refreshLog();
          connectWs(deepCode);
        }).catch((err) => status('Room not found: ' + err.message));
      } else {
        joinRoom(deepCode);
      }
    } else {
      // Reconnect to the last room remembered by this browser.
      try {
        const saved = JSON.parse(localStorage.getItem('p24.lastRoom') || 'null');
        if (saved && saved.code) {
          if ($('room-code')) $('room-code').value = saved.code;
          status('Reconnecting to last room ' + saved.code + '…');
          api('/api/rooms/' + encodeURIComponent(saved.code)).then((room) => {
            renderRoom(room);
            connectWs(saved.code);
            refreshLog();
            return room;
          }).catch(() => {
            try { localStorage.removeItem('p24.lastRoom'); } catch (_) {}
            status('No saved room found — create or join a room.');
          });
        }
      } catch (_) {}
    }
    connectWs();
    refreshLobby();
    refreshDecks();
    refreshImages();
    resolveCatalog();
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', wire);
  else wire();
})();
