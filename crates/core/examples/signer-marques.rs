//! Signe la liste des entreprises vérifiées (`crates/core/data/marques.json`).
//!
//! `cargo run -p maildowze-core --example signer-marques -- <fichier-de-cle>`
//! `cargo run -p maildowze-core --example signer-marques -- <fichier-de-cle> --nouvelle-cle`
//!
//! La clé privée reste hors du projet. Avec `--nouvelle-cle`, elle est créée et sa clé publique
//! est écrite dans `data/marques.cle` : les listes signées avec l'ancienne ne sont plus acceptées.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};

fn main() {
    let mut args = std::env::args().skip(1);
    let key_path = PathBuf::from(args.next().expect("chemin du fichier de clé"));
    let is_new = args.next().as_deref() == Some("--nouvelle-cle");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");

    if is_new {
        assert!(
            !key_path.exists(),
            "la clé existe déjà : {}",
            key_path.display()
        );
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).expect("hasard du système");
        if let Some(parent) = key_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&key_path, STANDARD.encode(secret)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let public = SigningKey::from_bytes(&secret).verifying_key().to_bytes();
        let bytes: Vec<String> = public.iter().map(|b| b.to_string()).collect();
        std::fs::write(
            data.join("marques.cle"),
            format!("[{}]\n", bytes.join(", ")),
        )
        .unwrap();
        println!("Nouvelle clé créée.");
    }

    let secret = std::fs::read_to_string(&key_path).expect("fichier de clé illisible");
    let secret: [u8; 32] = STANDARD
        .decode(secret.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .expect("clé abîmée");
    let base = std::fs::read_to_string(data.join("marques.json")).unwrap();
    let signature = SigningKey::from_bytes(&secret).sign(base.as_bytes());
    std::fs::write(
        data.join("marques.sig"),
        STANDARD.encode(signature.to_bytes()) + "\n",
    )
    .unwrap();
    println!("Liste signée.");
}
