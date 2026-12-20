# Participer

Merci de t'intéresser à Mail Dowze.

- **Une idée ou un bug :** ouvre une issue. Explique ce que tu as fait, ce que tu attendais et ce que tu as vu. N'y mets jamais de mot de passe, de vraie adresse ni de mail privé.
- **Une correction :** ouvre une pull request courte, sur un seul sujet, avec un test quand c'est possible.

Avant d'envoyer :

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Pour les choix d'interface, une règle : en cas de doute, l'app se comporte comme une messagerie, pas comme un logiciel de mail. L'interface, les commentaires et les documents sont en français ; les noms dans le code sont en anglais.

En proposant du code, tu acceptes qu'il soit publié sous [licence MIT](LICENSE).
