// Met en avant l'appareil de la personne et donne les liens directs de la dernière version.
'use strict';
const agent = navigator.userAgent;
const system = /iPhone|iPad/.test(agent) || (/Macintosh/.test(agent) && navigator.maxTouchPoints > 1)
  ? 'iphone'
  : /Android/.test(agent) ? 'android' : /Windows/.test(agent) ? 'windows' : /Mac/.test(agent) ? 'mac' : /Linux/.test(agent) ? 'linux' : '';
const card = document.querySelector(`[data-systeme="${system}"]`);
if (card) {
  card.classList.add('current');
  card.querySelector('h3').insertAdjacentHTML('beforeend', '<span class="current-label">Ton appareil</span>');
}
fetch('/api/versions')
  .then((r) => (r.ok ? r.json() : null))
  .then((latest) => {
    const note = document.getElementById('version');
    if (!latest || !latest.version) {
      note.textContent = 'Pas encore de version publiée : les liens mènent à la page des versions du projet.';
      note.hidden = false;
      return;
    }
    for (const link of document.querySelectorAll('[data-fichier]')) {
      const file = latest[link.dataset.fichier];
      if (file) link.href = file;
    }
    note.textContent = `Version ${latest.version}.`;
    note.hidden = false;
  })
  .catch(() => {});
