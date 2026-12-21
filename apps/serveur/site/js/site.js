// Le bouton du haut dit « Mon compte » ou « Se connecter » selon la session.
'use strict';
fetch('/api/compte', { credentials: 'same-origin' })
  .then((r) => {
    const link = document.querySelector('[data-compte]');
    if (link && r.status === 401) link.textContent = 'Se connecter';
  })
  .catch(() => {});
