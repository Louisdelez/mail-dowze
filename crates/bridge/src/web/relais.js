// Mail Dowze par le relais de dmail.dowze.ch : le téléphone joint l'ordinateur de partout.
// Chiffrement de bout en bout, même protocole que crates/bridge/src/chiffre.rs :
// clés P-256 (la clé privée du téléphone ne quitte jamais le navigateur), ECDH, HKDF-SHA256, AES-256-GCM.
'use strict';

const Relais = (() => {
  const subtle = crypto.subtle;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const INFO = encoder.encode('mail-dowze relais 1');

  function b64(bytes) {
    bytes = new Uint8Array(bytes);
    let text = '';
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(text).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }
  function unb64(text) {
    const plain = atob(text.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((text.length + 3) % 4));
    return Uint8Array.from(plain, (c) => c.charCodeAt(0));
  }
  function concat(...parts) {
    const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const part of parts) {
      out.set(part, at);
      at += part.length;
    }
    return out;
  }
  function nonce(counter) {
    const iv = new Uint8Array(12);
    const view = new DataView(iv.buffer);
    view.setUint32(4, Math.floor(counter / 2 ** 32));
    view.setUint32(8, counter >>> 0);
    return iv;
  }
  const random = (n) => crypto.getRandomValues(new Uint8Array(n));

  // Clés du téléphone, gardées dans le navigateur (IndexedDB), clé privée non exportable.
  function store(mode, act) {
    return new Promise((done, fail) => {
      const open = indexedDB.open('mail-dowze', 1);
      open.onupgradeneeded = () => open.result.createObjectStore('cles');
      open.onerror = () => fail(open.error);
      open.onsuccess = () => {
        const tx = open.result.transaction('cles', mode);
        const request = act(tx.objectStore('cles'));
        tx.oncomplete = () => done(request.result);
        tx.onerror = () => fail(tx.error);
      };
    });
  }
  async function deviceKeys() {
    let pair = await store('readonly', (s) => s.get('appareil'));
    if (!pair) {
      pair = await subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits']);
      await store('readwrite', (s) => s.put(pair, 'appareil'));
    }
    return { pair, raw: new Uint8Array(await subtle.exportKey('raw', pair.publicKey)) };
  }
  const importPublic = (raw) => subtle.importKey('raw', raw, { name: 'ECDH', namedCurve: 'P-256' }, true, []);
  async function ecdh(privateKey, publicRaw) {
    return new Uint8Array(await subtle.deriveBits({ name: 'ECDH', public: await importPublic(publicRaw) }, privateKey, 256));
  }
  async function hmac(secret, label, device, computer) {
    const key = await subtle.importKey('raw', secret, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
    return new Uint8Array(await subtle.sign('HMAC', key, concat(encoder.encode(label), device, computer)));
  }
  const same = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);

  // Associations : ordinateur → sa clé publique (venue du QR code, jamais du serveur).
  function pairings() {
    try {
      return JSON.parse(localStorage.getItem('appairages')) || {};
    } catch {
      return {};
    }
  }
  function savePairing(computer, key) {
    const all = pairings();
    all[computer] = key;
    localStorage.setItem('appairages', JSON.stringify(all));
    localStorage.setItem('ordinateur', computer);
  }
  function forget(computer) {
    const all = pairings();
    delete all[computer];
    localStorage.setItem('appairages', JSON.stringify(all));
    if (localStorage.getItem('ordinateur') === computer) localStorage.removeItem('ordinateur');
  }

  /** Lien `…/app/#associer=<ordinateur>.<secret>.<clé>` lu dans l'adresse ou collé. */
  function readLink(text) {
    const match = /associer=([0-9a-f-]{36})\.([A-Za-z0-9_-]{22})\.([A-Za-z0-9_-]{87})/.exec(text || '');
    return match && { computer: match[1], secret: match[2], key: match[3] };
  }
  function takePending() {
    const fromAddress = readLink(location.hash);
    if (fromAddress) {
      sessionStorage.setItem('associer', JSON.stringify(fromAddress));
      history.replaceState(null, '', location.pathname);
    }
    try {
      return JSON.parse(sessionStorage.getItem('associer'));
    } catch {
      return null;
    }
  }

  // Connexion en cours.
  let socket = null;
  let handlers = {};
  let session = null;
  let opened = null;
  let pending = new Map();
  let nextId = 1;
  let sending = Promise.resolve();
  let receiving = Promise.resolve();
  let retry = null;

  function resetSession() {
    session = null;
    let open;
    opened = new Promise((resolve) => (open = resolve));
    opened.resolve = open;
  }

  function rawSend(data) {
    if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ donnees: JSON.stringify(data) }));
  }

  async function hello() {
    const { raw } = await deviceKeys();
    const ephemeral = await subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits']);
    const ephemeralRaw = new Uint8Array(await subtle.exportKey('raw', ephemeral.publicKey));
    const n = random(16);
    session = { state: 'bonjour', ephemeral, ephemeralRaw, n, deviceRaw: raw };
    rawSend({ t: 'bonjour', cle: b64(raw), eph: b64(ephemeralRaw), n: b64(n) });
  }

  async function finishHello(answer, computer) {
    const { pair } = await deviceKeys();
    const computerKey = unb64(pairings()[computer]);
    const computerEph = unb64(answer.eph);
    const material = concat(await ecdh(session.ephemeral.privateKey, computerEph), await ecdh(pair.privateKey, computerKey));
    const info = concat(INFO, session.deviceRaw, computerKey, session.ephemeralRaw, computerEph);
    const base = await subtle.importKey('raw', material, 'HKDF', false, ['deriveBits']);
    const bits = new Uint8Array(
      await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: concat(session.n, unb64(answer.n)), info }, base, 512),
    );
    const aes = (bytes) => subtle.importKey('raw', bytes, 'AES-GCM', false, ['encrypt', 'decrypt']);
    const up = await aes(bits.slice(0, 32));
    const down = await aes(bits.slice(32));
    const proof = await subtle.decrypt({ name: 'AES-GCM', iv: nonce(0) }, down, unb64(answer.preuve));
    if (decoder.decode(proof) !== 'pret') throw new Error('preuve');
    session = { state: 'ouvert', up, down, sent: 0, received: 1 };
    opened.resolve();
  }

  function seal(plain) {
    const step = sending.then(async () => {
      await opened;
      const counter = session.sent++;
      const sealed = await subtle.encrypt({ name: 'AES-GCM', iv: nonce(counter) }, session.up, encoder.encode(plain));
      rawSend({ t: 'c', d: b64(sealed) });
    });
    sending = step.catch(() => {});
    return step;
  }

  function onSealed(data) {
    const current = session;
    const counter = current.received++;
    receiving = receiving.then(async () => {
      let message;
      try {
        message = JSON.parse(decoder.decode(await subtle.decrypt({ name: 'AES-GCM', iv: nonce(counter) }, current.down, unb64(data))));
      } catch {
        socket?.close();
        return;
      }
      if (message.evenement) handlers.onEvent?.();
      const waiting = pending.get(message.id);
      if (waiting) {
        pending.delete(message.id);
        if (message.s >= 200 && message.s < 300) waiting.resolve(message.b);
        else waiting.reject(new Error(message.b?.erreur || 'Erreur'));
      }
    });
  }

  /** Se connecte à l'ordinateur ; associe d'abord ce téléphone si un lien est en attente. */
  function connect(computer, toPair, options) {
    handlers = options;
    clearTimeout(retry);
    socket?.close();
    resetSession();
    const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${scheme}//${location.host}/api/relais?ordinateur=${encodeURIComponent(computer)}`);
    socket = ws;
    ws.onmessage = async (event) => {
      const frame = JSON.parse(event.data);
      if (frame.type === 'etat') {
        handlers.onState?.(frame.present ? 'present' : 'absent');
        if (frame.present && !session) {
          if (toPair) {
            const { raw } = await deviceKeys();
            const proof = await hmac(unb64(toPair.secret), 'associer', raw, unb64(toPair.key));
            rawSend({ t: 'associer', cle: b64(raw), nom: deviceName(), preuve: b64(proof) });
          } else await hello();
        }
        return;
      }
      if (frame.type !== 'message') return;
      const answer = JSON.parse(frame.donnees);
      if (answer.t === 'c' && session?.state === 'ouvert') return onSealed(answer.d);
      if (answer.t === 'associe' && toPair) {
        const { raw } = await deviceKeys();
        const expected = await hmac(unb64(toPair.secret), 'associe', raw, unb64(toPair.key));
        if (!same(expected, unb64(answer.preuve))) return handlers.onRefused?.('Réponse inattendue de l’ordinateur.');
        savePairing(toPair.computer, toPair.key);
        sessionStorage.removeItem('associer');
        toPair = null;
        handlers.onPaired?.();
        return hello();
      }
      if (answer.t === 'refuse') {
        sessionStorage.removeItem('associer');
        return handlers.onRefused?.(answer.raison);
      }
      if (answer.t === 'inconnu') {
        forget(computer);
        return handlers.onRefused?.('Ce téléphone n’est plus associé à cet ordinateur. Associe-le de nouveau.');
      }
      if (answer.t === 'bonjour' && session?.state === 'bonjour') {
        try {
          await finishHello(answer, computer);
          handlers.onState?.('ouvert');
        } catch {
          ws.close();
        }
      }
    };
    ws.onclose = () => {
      if (socket !== ws) return;
      for (const waiting of pending.values()) waiting.reject(new Error('Connexion coupée.'));
      pending.clear();
      handlers.onState?.('coupe');
      resetSession();
      retry = setTimeout(() => connect(computer, toPair, handlers), 4000);
    };
  }

  /** Demande à l'ordinateur, à travers le tunnel chiffré. */
  function call(path, body) {
    const id = nextId++;
    const request = { id, m: body ? 'POST' : 'GET', p: path, b: body ?? null };
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error('Ton ordinateur ne répond pas. Vérifie qu’il est allumé avec Mail Dowze ouvert.'));
      }, 20000);
      pending.set(id, {
        resolve: (v) => (clearTimeout(timer), resolve(v)),
        reject: (e) => (clearTimeout(timer), reject(e)),
      });
      seal(JSON.stringify(request)).catch(reject);
    });
  }

  function deviceName() {
    const agent = navigator.userAgent;
    if (/iPhone/.test(agent)) return 'iPhone';
    if (/iPad/.test(agent)) return 'iPad';
    if (/Android/.test(agent)) return 'Android';
    if (/Macintosh/.test(agent)) return 'Mac';
    if (/Windows/.test(agent)) return 'PC Windows';
    return 'Navigateur';
  }

  return { call, connect, pairings, readLink, takePending, forget };
})();
