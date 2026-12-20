// Mail Dowze sur le téléphone : affiche les conversations du PC et envoie par lui.
'use strict';

const app = document.getElementById('app');
const BADGE =
  '<svg class="badge" viewBox="0 0 24 24" aria-label="Entreprise vérifiée"><path fill="#0a84ff" d="M12 1.5l2.6 1.9 3.2-.1 1 3.1 2.6 1.9-1 3.1 1 3.1-2.6 1.9-1 3.1-3.2-.1L12 22.5l-2.6-1.9-3.2.1-1-3.1-2.6-1.9 1-3.1-1-3.1 2.6-1.9 1-3.1 3.2.1z"/><path d="M7.8 12.3l2.8 2.8 5.6-5.8" stroke="#fff" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>';

const PEOPLE =
  '<svg viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path fill="#fff" d="M9 11.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zm7.5 0a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM2 19c0-3.3 3.1-5.5 7-5.5s7 2.2 7 5.5v.5H2zm15.5.5V19c0-1.7-.7-3.2-1.9-4.3 3.2.1 6.4 1.8 6.4 4.4v.4z"/></svg>';

let token = localStorage.getItem('jeton');
let open = null; // clé de la conversation affichée
let events = null;
let section = 'conversations';

function esc(text) {
  return String(text ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
}

async function call(path, body) {
  const options = { headers: { Authorization: 'Bearer ' + token } };
  if (body) {
    options.method = 'POST';
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const answer = await fetch(path, options);
  if (answer.status === 401) {
    localStorage.removeItem('jeton');
    token = null;
    showPairing('Ce téléphone n’est plus associé. Demande un nouveau code sur ton ordinateur.');
    throw new Error('non associé');
  }
  const json = await answer.json();
  if (!answer.ok) throw new Error(json.erreur || 'Erreur');
  return json;
}

function when(text) {
  if (!text) return '';
  const date = new Date(text);
  const now = new Date();
  if (date.toDateString() === now.toDateString()) return date.toLocaleTimeString('fr-CH', { hour: '2-digit', minute: '2-digit' });
  const days = (now - date) / 86400000;
  if (days < 6) return date.toLocaleDateString('fr-CH', { weekday: 'long' });
  return date.toLocaleDateString('fr-CH', { day: 'numeric', month: 'numeric', year: '2-digit' });
}

function initial(title) {
  return esc((title || '?').trim().charAt(0).toUpperCase());
}

// Association

function showPairing(problem) {
  const fromLink = new URLSearchParams(location.hash.slice(1)).get('code') || '';
  app.innerHTML = `
    <form class="pair">
      <h1>Mail Dowze</h1>
      <p class="soft">Sur ton ordinateur, ouvre Mail Dowze → Gérer les boîtes → Téléphone, puis écris ici le code affiché.</p>
      <input inputmode="numeric" autocomplete="one-time-code" maxlength="8" placeholder="Code" aria-label="Code d’association" value="${esc(fromLink)}">
      <button class="prominent" type="submit">Associer ce téléphone</button>
      <p class="error" role="alert">${esc(problem || '')}</p>
    </form>`;
  const form = app.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const code = form.querySelector('input').value.replace(/\D/g, '');
    try {
      const answer = await fetch('/api/appairer', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ code, nom: deviceName() }),
      });
      const json = await answer.json();
      if (!answer.ok) throw new Error(json.erreur);
      token = json.jeton;
      localStorage.setItem('jeton', token);
      history.replaceState(null, '', '/');
      start();
    } catch (error) {
      form.querySelector('.error').textContent = error.message || 'Le PC ne répond pas.';
    }
  });
  if (fromLink.length === 8) form.requestSubmit();
}

function deviceName() {
  const agent = navigator.userAgent;
  if (/iPhone/.test(agent)) return 'iPhone';
  if (/iPad/.test(agent)) return 'iPad';
  if (/Android/.test(agent)) return 'Android';
  return 'Navigateur';
}

// Liste

async function showList() {
  open = null;
  let data;
  try {
    data = await call('/api/conversations');
  } catch {
    return;
  }
  if (open) return;
  const shown = data.conversations.filter((c) =>
    section === 'demandes' ? c.demande && !c.archivee : section === 'archivees' ? c.archivee : !c.demande && !c.archivee,
  );
  const requests = data.conversations.filter((c) => c.demande && !c.archivee).length;
  const title = { conversations: 'Messages', demandes: 'Demandes', archivees: 'Archivées' }[section];
  app.innerHTML = `
    ${section === 'conversations' ? `<h1 class="big">${title}</h1>` : `<header><button class="back">‹ Retour</button><h1>${title}</h1><span class="spacer"></span></header>`}
    ${location.protocol === 'http:' && !['localhost', '127.0.0.1'].includes(location.hostname) ? '<p class="warning">Connexion non chiffrée : à n’utiliser que chez toi.</p>' : ''}
    <ul class="list">
      ${section === 'conversations' && requests ? `<li><button class="row" data-section="demandes"><span class="row-text"><span class="row-top"><strong>Demandes</strong><small>${requests} ›</small></span></span></button></li>` : ''}
      ${shown
        .map(
          (c) => `<li><button class="row" data-cle="${esc(c.cle)}">
            <span class="avatar ${esc(c.genre)}">${c.genre === 'groupe' ? PEOPLE : initial(c.titre)}</span>
            <span class="row-text">
              <span class="row-top"><strong>${esc(c.titre)}${c.badge ? BADGE : ''}</strong><small>${esc(when(c.quand))}</small>${c.nonLus ? `<span class="unread">${c.nonLus}</span>` : ''}</span>
              <p>${esc(c.apercu)}</p>
            </span></button></li>`,
        )
        .join('')}
      ${shown.length ? '' : '<li class="centre soft">Aucune conversation.</li>'}
      ${section === 'conversations' ? '<li><button class="row soft" data-section="archivees">Archivées ›</button></li>' : ''}
    </ul>`;
  app.querySelector('.back')?.addEventListener('click', () => {
    section = 'conversations';
    showList();
  });
  for (const row of app.querySelectorAll('[data-cle]')) row.addEventListener('click', () => showThread(row.dataset.cle));
  for (const row of app.querySelectorAll('[data-section]'))
    row.addEventListener('click', () => {
      section = row.dataset.section;
      showList();
    });
}

// Conversation

async function showThread(key, keepDraft) {
  open = key;
  let data;
  try {
    data = await call('/api/conversation?cle=' + encodeURIComponent(key));
  } catch {
    return;
  }
  if (open !== key) return;
  const draft = keepDraft ?? '';
  let last = null;
  const items = data.messages
    .map((m) => {
      const at = new Date(m.quand);
      const stamp = !last || at - last > 3600000 ? `<p class="stamp">${esc(when(m.quand))}</p>` : '';
      last = at;
      const state =
        m.moi && m.etat !== 'parti'
          ? `<span class="state ${m.etat}">${m.etat === 'echec' ? 'Pas envoyé. ' + esc(m.echec) : 'Envoi…'}</span>`
          : '';
      const files = m.fichiers.map((f) => `<span class="file">📎 ${esc(f.nom)}</span>`).join('');
      const bubble =
        m.texte || m.sujet || m.citation
          ? `<div class="bubble">${m.citation ? `<blockquote>${esc(m.citation)}</blockquote>` : ''}${m.sujet ? `<strong>${esc(m.sujet)}</strong>` : ''}${esc(m.texte)}</div>`
          : '';
      return `${stamp}<div class="msg ${m.moi ? 'moi' : ''}">${m.auteur ? `<span class="author">${esc(m.auteur)}</span>` : ''}${files}${bubble}${state}</div>`;
    })
    .join('');
  app.innerHTML = `
    <header><button class="back">‹ Retour</button><h1>${esc(data.titre)}${data.badge ? BADGE : ''}</h1><span class="spacer"></span></header>
    <div class="thread">${items}</div>
    ${data.demande ? '<p class="no-reply">Accepte ou bloque cette demande depuis ton ordinateur.</p>' : ''}
    ${
      data.peutRepondre
        ? `<form class="composer"><textarea rows="1" placeholder="Message" aria-label="Message">${esc(draft)}</textarea><button type="submit" aria-label="Envoyer">↑</button></form>`
        : '<p class="no-reply">Cette adresse ne reçoit pas de réponse.</p>'
    }`;
  const thread = app.querySelector('.thread');
  thread.scrollTop = thread.scrollHeight;
  app.querySelector('.back').addEventListener('click', showList);
  const form = app.querySelector('form');
  if (form) {
    const field = form.querySelector('textarea');
    const button = form.querySelector('button');
    const update = () => {
      button.disabled = !field.value.trim();
      // Le champ grandit avec le texte, jusqu'à sa hauteur maximale.
      field.style.height = 'auto';
      field.style.height = field.scrollHeight + 2 + 'px';
    };
    field.addEventListener('input', update);
    update();
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      const texte = field.value.trim();
      if (!texte) return;
      button.disabled = true;
      try {
        await call('/api/envoyer', { cle: key, texte });
        field.value = '';
      } catch (error) {
        alert(error.message);
      }
      update();
    });
  }
  if (data.messages.some((m) => !m.moi)) call('/api/lire', { cle: key }).catch(() => {});
}

// Nouveautés envoyées par le PC

function listen() {
  events?.close();
  events = new EventSource('/api/evenements?jeton=' + encodeURIComponent(token));
  let pending = null;
  events.onmessage = () => {
    clearTimeout(pending);
    pending = setTimeout(() => {
      if (open) {
        const field = app.querySelector('textarea');
        showThread(open, field ? field.value : '');
      } else showList();
    }, 250);
  };
}

function start() {
  if (!token) return showPairing();
  showList();
  listen();
}

if ('serviceWorker' in navigator && window.isSecureContext) navigator.serviceWorker.register('/sw.js').catch(() => {});
start();
