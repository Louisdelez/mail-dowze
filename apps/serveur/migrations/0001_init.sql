-- Mail Dowze : comptes, préférences, boîtes retenues, ordinateurs.
-- Aucun mot de passe de boîte mail ni aucun mail n'est jamais gardé ici.

CREATE TABLE comptes (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email         TEXT NOT NULL UNIQUE,
    mot_de_passe  TEXT NOT NULL,          -- empreinte Argon2id
    nom           TEXT NOT NULL DEFAULT '',
    cree_le       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Sessions : navigateur (cookie) ou ordinateur (app Mail Dowze). Seule l'empreinte du jeton est gardée.
-- Une session d'ordinateur est aussi l'ordinateur lui-même pour le relais.
CREATE TABLE sessions (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    jeton         BYTEA NOT NULL UNIQUE,  -- SHA-256 du jeton
    compte        UUID NOT NULL REFERENCES comptes(id) ON DELETE CASCADE,
    genre         TEXT NOT NULL CHECK (genre IN ('navigateur', 'ordinateur')),
    nom           TEXT NOT NULL DEFAULT '',
    cle_publique  TEXT,                   -- clé publique P-256 de l'ordinateur (relais)
    cree_le       TIMESTAMPTZ NOT NULL DEFAULT now(),
    vu_le         TIMESTAMPTZ NOT NULL DEFAULT now(),
    expire_le     TIMESTAMPTZ NOT NULL
);
CREATE INDEX sessions_compte_idx ON sessions(compte);

-- Réglages, contacts et décisions de l'app (bloqué, accepté, archivé), tels que l'app les envoie.
CREATE TABLE preferences (
    compte        UUID PRIMARY KEY REFERENCES comptes(id) ON DELETE CASCADE,
    donnees       JSONB NOT NULL,
    modifie_le    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Boîtes mail ajoutées dans l'app : adresse et réglages du serveur, jamais le mot de passe.
CREATE TABLE boites (
    compte        UUID NOT NULL REFERENCES comptes(id) ON DELETE CASCADE,
    adresse       TEXT NOT NULL,
    service       TEXT NOT NULL DEFAULT '',
    nom           TEXT NOT NULL DEFAULT '',
    reglages      JSONB NOT NULL DEFAULT '{}'::jsonb,
    position      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (compte, adresse)
);
