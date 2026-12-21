// Page du compte : connexion, inscription, ordinateurs, boîtes retenues, sécurité.
'use strict';

const root = document.getElementById('compte');

function esc(text) {
  return String(text ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
}

async function api(path, options = {}) {
  const answer = await fetch(path, {
    credentials: 'same-origin',
    ...options,
    headers: options.body ? { 'Content-Type': 'application/json' } : {},
  });
  const json = await answer.json().catch(() => ({}));
  if (!answer.ok) {
    const error = new Error(json.erreur || 'Le serveur ne répond pas.');
    error.status = answer.status;
    throw error;
  }
  return json;
}

function when(text) {
  const date = new Date(text);
  const minutes = (Date.now() - date) / 60000;
  if (minutes < 2) return 'à l’instant';
  if (minutes < 60) return `il y a ${Math.round(minutes)} min`;
  return date.toLocaleString('fr-CH', { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' });
}

function showForm(creating, problem = '') {
  root.innerHTML = `
    <div class="panel">
      <h1>${creating ? 'Créer un compte' : 'Se connecter'}</h1>
      <p class="sub">${creating ? 'Un compte pour garder tes réglages et ouvrir tes mails sur ton téléphone.' : 'Avec ton compte Mail Dowze.'}</p>
      <form class="form">
        ${creating ? '<input name="nom" autocomplete="name" placeholder="Ton nom" aria-label="Ton nom" maxlength="60">' : ''}
        <input name="email" type="email" autocomplete="username" placeholder="Adresse e-mail" aria-label="Adresse e-mail" required>
        <input name="motDePasse" type="password" autocomplete="${creating ? 'new-password' : 'current-password'}" placeholder="Mot de passe${creating ? ' (10 caractères au moins)' : ''}" aria-label="Mot de passe" required minlength="${creating ? 10 : 1}">
        <button class="pill" type="submit">${creating ? 'Créer mon compte' : 'Se connecter'}</button>
        <p class="error" role="alert">${esc(problem)}</p>
      </form>
      <p class="switch">${creating ? 'Déjà un compte ?' : 'Pas encore de compte ?'} <button type="button">${creating ? 'Se connecter' : 'Créer un compte'}</button></p>
    </div>`;
  root.querySelector('.switch button').addEventListener('click', () => {
    history.replaceState(null, '', creating ? '#connexion' : '#inscription');
    showForm(!creating);
  });
  const form = root.querySelector('form');
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    form.querySelector('button').disabled = true;
    try {
      await api(creating ? '/api/inscription' : '/api/connexion', {
        method: 'POST',
        body: JSON.stringify(Object.fromEntries(new FormData(form))),
      });
      history.replaceState(null, '', '/compte/');
      load();
    } catch (error) {
      showForm(creating, error.message);
    }
  });
  form.querySelector('input').focus();
}

function show(me) {
  const computers = me.ordinateurs.length
    ? me.ordinateurs
        .map(
          (c) => `<li><span class="dot ${c.enLigne ? 'on' : ''}" title="${c.enLigne ? 'En ligne' : 'Hors ligne'}"></span>
          <span class="grow">${esc(c.nom || 'Ordinateur')}<small>${c.enLigne ? 'En ligne maintenant' : 'Vu ' + esc(when(c.vuLe))}</small></span>
          <button class="plain red" data-retirer="${esc(c.id)}">Déconnecter</button></li>`,
        )
        .join('')
    : '<li class="empty">Aucun ordinateur. Installe l’app et connecte-toi avec ce compte.</li>';
  const boxes = me.boites.length
    ? me.boites.map((b) => `<li><span class="grow">${esc(b.adresse)}<small>${esc(b.service || 'Réglée à la main')}</small></span></li>`).join('')
    : '<li class="empty">Aucune boîte pour l’instant. Celles que tu ajoutes dans l’app apparaîtront ici.</li>';
  const browsers = me.navigateurs
    .map(
      (b) => `<li><span class="grow">${b.id === me.session ? 'Ce navigateur' : 'Navigateur'}<small>Vu ${esc(when(b.vuLe))}</small></span>
      ${b.id === me.session ? '' : `<button class="plain red" data-retirer="${esc(b.id)}">Déconnecter</button>`}</li>`,
    )
    .join('');
  root.innerHTML = `
    <div class="dash">
      <h1>Bonjour${me.nom ? ' ' + esc(me.nom) : ''}</h1>
      <p class="hello">${esc(me.email)}</p>
      <div class="box">
        <h2>Ordinateurs</h2>
        <p class="hint">L’app Mail Dowze connectée à ce compte. Ton téléphone y accède par une connexion chiffrée de bout en bout.</p>
        <ul class="rows">${computers}</ul>
      </div>
      <div class="box">
        <h2>Téléphone</h2>
        <p class="hint">Ouvre l’app web sur ton téléphone, connecte-toi, puis scanne le QR code affiché par ton ordinateur (Réglages → Accès depuis le téléphone).</p>
        <a class="pill small" href="/app/">Ouvrir l’app web</a> <a class="plain" href="/telecharger#telephone">L’installer sur l’écran d’accueil</a>
      </div>
      <div class="box">
        <h2>Boîtes mail retenues</h2>
        <p class="hint">Sur un nouvel ordinateur, tu les retrouves prêtes à reconnecter. Leurs mots de passe ne quittent jamais ton ordinateur.</p>
        <ul class="rows">${boxes}</ul>
        <p class="hint">${me.preferencesLe ? 'Réglages et contacts enregistrés ' + esc(when(me.preferencesLe)) + '.' : 'Aucun réglage enregistré pour l’instant.'}</p>
      </div>
      <div class="box">
        <h2>Navigateurs connectés</h2>
        <ul class="rows">${browsers}</ul>
      </div>
      <div class="box">
        <h2>Sécurité</h2>
        <form class="inline-form" id="mot-de-passe">
          <input name="ancien" type="password" autocomplete="current-password" placeholder="Mot de passe actuel" aria-label="Mot de passe actuel" required>
          <input name="nouveau" type="password" autocomplete="new-password" placeholder="Nouveau mot de passe (10 caractères au moins)" aria-label="Nouveau mot de passe" minlength="10" required>
          <button class="pill small" type="submit">Changer le mot de passe</button>
          <p class="error" role="alert"></p>
        </form>
      </div>
      <div class="box">
        <h2>Quitter</h2>
        <p><button class="pill small ghost" id="deconnexion">Se déconnecter</button></p>
        <form class="inline-form" id="supprimer">
          <p class="hint">Supprimer le compte efface aussitôt tes réglages, tes boîtes retenues et déconnecte tes ordinateurs. Tes mails restent sur tes ordinateurs et chez tes services mail.</p>
          <input name="motDePasse" type="password" autocomplete="current-password" placeholder="Mot de passe, pour confirmer" aria-label="Mot de passe pour confirmer" required>
          <button class="pill small danger" type="submit">Supprimer mon compte</button>
          <p class="error" role="alert"></p>
        </form>
      </div>
    </div>`;
  for (const button of root.querySelectorAll('[data-retirer]')) {
    button.addEventListener('click', async () => {
      if (!confirm('Déconnecter cet appareil de ton compte ?')) return;
      await api('/api/sessions/' + button.dataset.retirer, { method: 'DELETE' }).catch((e) => alert(e.message));
      load();
    });
  }
  root.querySelector('#deconnexion').addEventListener('click', async () => {
    await api('/api/deconnexion', { method: 'POST' }).catch(() => {});
    showForm(false);
  });
  const password = root.querySelector('#mot-de-passe');
  password.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      await api('/api/compte/mot-de-passe', { method: 'POST', body: JSON.stringify(Object.fromEntries(new FormData(password))) });
      password.reset();
      password.querySelector('.error').textContent = 'Mot de passe changé. Les autres navigateurs devront se reconnecter.';
    } catch (error) {
      password.querySelector('.error').textContent = error.message;
    }
  });
  const removal = root.querySelector('#supprimer');
  removal.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (!confirm('Supprimer définitivement ton compte Mail Dowze ?')) return;
    try {
      await api('/api/compte/supprimer', { method: 'POST', body: JSON.stringify(Object.fromEntries(new FormData(removal))) });
      showForm(true, 'Ton compte a été supprimé.');
    } catch (error) {
      removal.querySelector('.error').textContent = error.message;
    }
  });
}

async function load() {
  try {
    show(await api('/api/compte'));
  } catch (error) {
    if (error.status === 401) showForm(location.hash === '#inscription');
    else root.innerHTML = `<p class="panel error">${esc(error.message)}</p>`;
  }
}

load();
