// P24 MTG Analysis Suite local UI — clean-room, relative APIs, no external URLs.
// Shared room protocol actions used by this UI include INCREMENT_LIFE,
// DECREMENT_LIFE, RESET_GAME, SET_LIFE_REQUEST, SEAT_UPDATE, COUNTER, CHAT,
// DRAW, LOAD_DECK, SHUFFLE, PLAY_CARD, MOVE_CARD, TAP, ATTACK and NEXT_TURN.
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

  function currentSeat() {
    const sel = $('seat-select');
    return sel && sel.value ? Number(sel.value) : 1;
  }

  function shareUrl(room) {
    const code = room && (room.code || room.roomId);
    if (!code) return '';
    return location.origin + '/r/' + encodeURIComponent(code);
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
    if (($('room-code')) && !$('room-code').value) $('room-code').value = room.code || room.roomId || '';

    const seats = room.seats || [];
    const seatsEl = $('seats');
    if (seatsEl) {
      seatsEl.innerHTML = seats.map((seat) => {
        const counters = Object.entries(seat.counters || {}).map(([k, v]) => '<li>' + esc(k) + ': ' + esc(v) + '</li>').join('');
        return '<article class="seat' + (seat.seat === room.turn_seat ? ' active' : '') + '" style="--seat-color:' + esc(seat.color) + '" data-seat="' + seat.seat + '">' +
          '<h3>Seat ' + seat.seat + ' · ' + esc(seat.name) + '</h3>' +
          '<p class="note">' + (seat.connected ? 'online' : 'disconnected') + ' · ' + esc(seat.user_id) + '</p>' +
          '<div class="life-total" aria-label="Life total seat ' + seat.seat + '">' + seat.life + '</div>' +
          '<div class="life-controls">' +
          '<button type="button" data-life-seat="' + seat.seat + '" data-life-delta="1" aria-label="Increase life for seat ' + seat.seat + '">+</button>' +
          '<button type="button" data-life-seat="' + seat.seat + '" data-life-delta="-1" aria-label="Decrease life for seat ' + seat.seat + '">-</button>' +
          '</div>' +
          '<p class="note">hand ' + seat.hand_count + ' · battlefield ' + seat.battlefield_count + ' · library ' + seat.library_count + '</p>' +
          '<ul class="counter-list">' + counters + '</ul>' +
          '</article>';
      }).join('');
      document.querySelectorAll('[data-life-seat]').forEach((btn) => {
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
      sel.innerHTML = seats.map((s) => '<option value="' + s.seat + '">Seat ' + s.seat + ' — ' + esc(s.name) + ' (' + s.life + ')</option>').join('') +
        (room.spectators || []).map((s, i) => '<option value="0">Spectator — ' + esc(s.name) + '</option>').slice(0, 0).join('');
      if (prev && Array.from(sel.options).some((o) => o.value === prev)) sel.value = prev;
    }
    renderZones();
  }

  function mySeat() {
    const seat = currentSeat();
    if (seat) return seat;
    const seats = (state.room && state.room.seats) || [];
    const mine = seats.find((s) => s.user_id === state.userId);
    return mine ? mine.seat : 1;
  }

  function renderZones() {
    if (!state.room) return;
    const seatNo = mySeat();
    const seat = (state.room.seats || []).find((s) => s.seat === seatNo) || (state.room.seats || [])[0];
    if (!seat) return;
    ['hand', 'battlefield', 'graveyard', 'exile', 'library'].forEach((zone) => {
      const el = $('zone-' + zone);
      if (!el) return;
      el.innerHTML = (seat[zone] || []).map((card) => {
        const cls = [card.tapped ? 'tapped' : '', card.attacking ? 'attacking' : ''].filter(Boolean).join(' ');
        return '<li draggable="true" data-card-id="' + card.id + '" data-card-name="' + esc(card.name) + '" data-zone="' + zone + '" class="' + cls + '">' +
          esc(card.name) + (card.tapped ? ' (tapped)' : '') + (card.attacking ? ' → seat ' + card.attacking_target : '') + '</li>';
      }).join('');
    });
    document.querySelectorAll('.zone li').forEach((li) => {
      li.addEventListener('dragstart', (ev) => {
        ev.dataTransfer.setData('text/plain', JSON.stringify({
          card_id: Number(li.getAttribute('data-card-id')),
          card: li.getAttribute('data-card-name'),
          from: li.getAttribute('data-zone')
        }));
      });
      li.addEventListener('click', () => {
        const zone = li.getAttribute('data-zone');
        if (zone === 'hand') sendAction('PLAY_CARD', { seat: mySeat(), card_id: Number(li.getAttribute('data-card-id')) });
        else if (zone === 'battlefield') sendAction('TAP', { seat: mySeat(), card_id: Number(li.getAttribute('data-card-id')) });
      });
    });
    document.querySelectorAll('.zone.dropzone').forEach((zoneEl) => {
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
      return '<li data-seq="' + e.seq + '">' + esc(text) + '</li>';
    }).join('');
  }

  async function refreshLog() {
    if (!state.room) return;
    try {
      const log = await api('/api/rooms/' + encodeURIComponent(state.room.code || state.room.roomId) + '/log');
      renderLog(log.entries || log.events || []);
    } catch (_) {}
  }

  function sendAction(type, fields) {
    if (!state.room) { status('Create or join a room first.'); return; }
    const code = state.room.code || state.room.roomId;
    const body = Object.assign({ type: type, user_id: state.userId }, fields || {});
    api('/api/rooms/' + encodeURIComponent(code) + '/action', { method: 'POST', body: body })
      .then((res) => {
        renderRoom(res.room);
        if (res.events) appendLocalEvents(res.events);
        refreshLog();
      })
      .catch((err) => status('Action error: ' + err.message));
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

  async function postRoomActionNoThrow() {}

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

  async function leaveRoom() {
    if (!state.room) return;
    const code = state.room.code || state.room.roomId;
    try {
      await api('/api/rooms/' + encodeURIComponent(code) + '/leave', {
        method: 'POST', body: { user_id: state.userId, seat: currentSeat() || null }
      });
      status('Left room ' + code);
    } catch (err) { status('Leave error: ' + err.message); }
  }

  function connectWs(initialCode) {
    if (state.ws && (state.ws.readyState === WebSocket.OPEN || state.ws.readyState === WebSocket.CONNECTING)) return;
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(proto + '//' + location.host + '/ws');
    state.ws = ws;
    ws.onopen = () => {
      state.wsRetries = 0;
      if ($('presence')) $('presence').textContent = 'Presence: connected';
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
        if (msg.room) renderRoom(msg.room);
        if ($('presence')) $('presence').textContent = 'Presence: ' + ((msg.users || []).length + 1) + ' in room';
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
          if (state.room) connectWs(state.room.code || state.room.roomId);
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
      return '<li><strong>' + esc(r.name || code) + '</strong> (' + esc(code) + ') — ' + esc(r.kind) +
        ' · seats ' + r.seatCount + '/' + r.maxSeats + ' · online ' + r.userCount +
        (r.isPrivate ? ' · password' : '') + (r.full ? ' · full' : '') +
        ' <button type="button" class="secondary" data-join-code="' + esc(code) + '">Join</button></li>';
    }).join('') || '<li>No hosted games yet.</li>';
    document.querySelectorAll('[data-join-code]').forEach((btn) => {
      btn.addEventListener('click', () => { $('room-code').value = btn.getAttribute('data-join-code'); joinRoom(); });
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
        '<li>#' + d.id + ' <strong>' + esc(d.name) + '</strong> (' + d.total_cards + ' cards)' +
        ' <button type="button" class="secondary" data-load-deck-id="' + d.id + '">Load in seat</button></li>'
      ).join('') || '<li>No decks yet.</li>';
      document.querySelectorAll('[data-load-deck-id]').forEach((btn) => {
        btn.addEventListener('click', () => sendAction('LOAD_DECK', { seat: mySeat(), deck_id: Number(btn.getAttribute('data-load-deck-id')), seed: 42 }));
      });
    } catch (err) { if (el) el.innerHTML = '<li>Deck error: ' + esc(err.message) + '</li>'; }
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

  function wire() {
    if (!document.body) return;
    const on = (id, ev, fn) => { const el = $(id); if (el) el.addEventListener(ev, fn); };
    on('room-form', 'submit', (ev) => { ev.preventDefault(); createRoom(); });
    on('join-room', 'click', () => joinRoom());
    on('leave-room', 'click', leaveRoom);
    on('reset-game', 'click', () => sendAction('RESET_GAME', {}));
    on('refresh-rooms', 'click', refreshLobby);
    on('copy-share', 'click', () => {
      const input = $('share-link');
      if (input && input.value) { input.select(); try { document.execCommand('copy'); } catch (_) {} status('Share link copied: ' + input.value); }
    });
    on('next-turn', 'click', () => sendAction('NEXT_TURN', {}));
    on('seat-form', 'submit', (ev) => {
      ev.preventDefault();
      const fields = { seat: currentSeat() };
      if ($('seat-name').value.trim()) fields.name = $('seat-name').value.trim();
      if ($('seat-color').value.trim()) fields.color = $('seat-color').value.trim();
      sendAction('SEAT_UPDATE', fields);
    });
    on('add-counter', 'click', () => sendAction('COUNTER', { seat: currentSeat(), name: $('counter-name').value.trim(), delta: Number($('counter-delta').value) || 1 }));
    on('remove-counter', 'click', () => sendAction('COUNTER', { seat: currentSeat(), name: $('counter-name').value.trim(), delta: -(Math.abs(Number($('counter-delta').value) || 1)) }));
    on('deck-search-form', 'submit', (ev) => { ev.preventDefault(); searchCards($('card-query').value, 'card-results'); });
    on('builder-search-form', 'submit', (ev) => { ev.preventDefault(); searchCards($('builder-query').value, 'builder-results'); });
    on('load-deck', 'click', () => sendAction('LOAD_DECK', { seat: mySeat(), deck_id: 1, seed: 42 }));
    on('shuffle-seat', 'click', () => sendAction('SHUFFLE', { seat: mySeat(), seed: Math.floor(Math.random() * 100000) }));
    on('draw-card', 'click', () => sendAction('DRAW', { seat: mySeat(), n: 1 }));
    on('chat-form', 'submit', (ev) => { ev.preventDefault(); const text = $('chat-text').value.trim(); if (text) { sendAction('CHAT', { seat: mySeat(), text: text }); $('chat-text').value = ''; } });
    on('save-deck', 'click', saveDeck);
    on('register-user', 'click', registerUser);
    on('login-user', 'click', loginUser);
    on('refresh-decks', 'click', refreshDecks);
    on('self-play-button', 'click', async () => {
      try {
        const room = await api('/api/rooms', { method: 'POST', body: {
          name: 'Debug', kind: 'mtgnode', self_play: true, max_seats: 2, starting_life: 20, user_id: state.userId
        }});
        renderRoom(room);
        connectWs(room.code);
        status('Self-play/debug room ' + room.code + ' ready (two mirrored seats).');
      } catch (err) { status('Self-play error: ' + err.message); }
    });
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
          const room = api('/api/rooms/' + encodeURIComponent(saved.code)).then((room) => {
            renderRoom(room);
            connectWs(saved.code);
            refreshLog();
            return room;
          }).catch(() => {});
          void room;
        }
      } catch (_) {}
    }
    refreshLobby();
    refreshDecks();
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', wire);
  else wire();
})();
