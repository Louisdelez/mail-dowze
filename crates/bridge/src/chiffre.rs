//! Chiffrement de bout en bout entre le téléphone et l'ordinateur, à travers le relais.
//!
//! Le même protocole est écrit en JavaScript dans `web/relais.js` (WebCrypto).
//!
//! - Clés P-256 ; publiques en SEC1 non compressé (65 octets), base64url sans `=`.
//! - Association : le QR code de l'ordinateur donne au téléphone la clé publique de l'ordinateur et un
//!   secret de 16 octets. Le téléphone prouve qu'il le connaît : HMAC-SHA256(secret, « associer » ‖
//!   clé du téléphone ‖ clé de l'ordinateur). Le relais ne voit jamais le secret.
//! - Chaque ouverture : clés éphémères des deux côtés ;
//!   matière = ECDH(éphémères) ‖ ECDH(clés durables) ;
//!   HKDF-SHA256(matière, sel = n_tél ‖ n_ord, info = « mail-dowze relais 1 » ‖ clé tél ‖ clé ord ‖
//!   éph tél ‖ éph ord) → 64 octets : clé montante (téléphone → ordinateur) puis descendante.
//! - Messages : AES-256-GCM, nonce = compteur sur 12 octets (gros-boutiste), un compteur par sens ;
//!   la preuve de l'ordinateur utilise le compteur descendant 0.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;

pub const INFO: &[u8] = b"mail-dowze relais 1";

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unb64(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("hasard du système");
    bytes
}

pub fn new_secret() -> SecretKey {
    loop {
        if let Ok(key) = SecretKey::from_slice(&random::<32>()) {
            return key;
        }
    }
}

pub fn public_bytes(key: &SecretKey) -> Vec<u8> {
    key.public_key().to_encoded_point(false).as_bytes().to_vec()
}

pub fn parse_public(bytes: &[u8]) -> Option<PublicKey> {
    (bytes.len() == 65)
        .then(|| PublicKey::from_sec1_bytes(bytes).ok())
        .flatten()
}

fn shared(secret: &SecretKey, public: &PublicKey) -> [u8; 32] {
    let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), public.as_affine());
    let mut out = [0; 32];
    out.copy_from_slice(shared.raw_secret_bytes());
    out
}

pub fn proof(secret: &[u8], label: &str, device: &[u8], computer: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("toute longueur");
    mac.update(label.as_bytes());
    mac.update(device);
    mac.update(computer);
    mac.finalize().into_bytes().to_vec()
}

pub fn proof_matches(
    secret: &[u8],
    label: &str,
    device: &[u8],
    computer: &[u8],
    given: &[u8],
) -> bool {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("toute longueur");
    mac.update(label.as_bytes());
    mac.update(device);
    mac.update(computer);
    mac.verify_slice(given).is_ok()
}

/// Clés d'une ouverture, du point de vue de celui qui les tient.
pub struct Session {
    send: Aes256Gcm,
    receive: Aes256Gcm,
    sent: u64,
    received: u64,
}

fn nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&counter.to_be_bytes());
    nonce
}

impl Session {
    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let sealed = self
            .send
            .encrypt(Nonce::from_slice(&nonce(self.sent)), plain)
            .expect("chiffrement");
        self.sent += 1;
        sealed
    }

    /// Refuse un message rejoué, modifié ou hors d'ordre.
    pub fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let plain = self
            .receive
            .decrypt(Nonce::from_slice(&nonce(self.received)), sealed)
            .ok()?;
        self.received += 1;
        Some(plain)
    }
}

pub struct Exchange<'a> {
    pub device_key: &'a [u8],
    pub computer_key: &'a [u8],
    pub device_ephemeral: &'a [u8],
    pub computer_ephemeral: &'a [u8],
    pub device_nonce: &'a [u8],
    pub computer_nonce: &'a [u8],
}

fn keys(
    exchange: &Exchange,
    ephemeral_shared: [u8; 32],
    static_shared: [u8; 32],
) -> ([u8; 32], [u8; 32]) {
    let mut material = [0; 64];
    material[..32].copy_from_slice(&ephemeral_shared);
    material[32..].copy_from_slice(&static_shared);
    let salt = [exchange.device_nonce, exchange.computer_nonce].concat();
    let info = [
        INFO,
        exchange.device_key,
        exchange.computer_key,
        exchange.device_ephemeral,
        exchange.computer_ephemeral,
    ]
    .concat();
    let mut out = [0; 64];
    Hkdf::<Sha256>::new(Some(&salt), &material)
        .expand(&info, &mut out)
        .expect("64 octets");
    let (mut up, mut down) = ([0; 32], [0; 32]);
    up.copy_from_slice(&out[..32]);
    down.copy_from_slice(&out[32..]);
    (up, down)
}

fn cipher(key: [u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(&key).expect("32 octets")
}

/// Côté ordinateur : clés de l'ouverture demandée par un téléphone connu.
pub fn computer_side(
    exchange: &Exchange,
    computer_secret: &SecretKey,
    computer_ephemeral: &SecretKey,
) -> Option<Session> {
    let device = parse_public(exchange.device_key)?;
    let device_ephemeral = parse_public(exchange.device_ephemeral)?;
    let (up, down) = keys(
        exchange,
        shared(computer_ephemeral, &device_ephemeral),
        shared(computer_secret, &device),
    );
    Some(Session {
        send: cipher(down),
        receive: cipher(up),
        sent: 0,
        received: 0,
    })
}

/// Côté téléphone (le vrai est en JavaScript ; celui-ci sert aux essais).
#[cfg(test)]
pub fn device_side(
    exchange: &Exchange,
    device_secret: &SecretKey,
    device_ephemeral: &SecretKey,
) -> Option<Session> {
    let computer = parse_public(exchange.computer_key)?;
    let computer_ephemeral = parse_public(exchange.computer_ephemeral)?;
    let (up, down) = keys(
        exchange,
        shared(device_ephemeral, &computer_ephemeral),
        shared(device_secret, &computer),
    );
    Some(Session {
        send: cipher(up),
        receive: cipher(down),
        sent: 0,
        received: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_deux_cotes_trouvent_les_memes_cles_et_refusent_la_triche() {
        let (pc, phone) = (new_secret(), new_secret());
        let (pc_eph, phone_eph) = (new_secret(), new_secret());
        let (pc_key, phone_key) = (public_bytes(&pc), public_bytes(&phone));
        let (pc_e, phone_e) = (public_bytes(&pc_eph), public_bytes(&phone_eph));
        let (n1, n2) = (random::<16>(), random::<16>());
        let exchange = Exchange {
            device_key: &phone_key,
            computer_key: &pc_key,
            device_ephemeral: &phone_e,
            computer_ephemeral: &pc_e,
            device_nonce: &n1,
            computer_nonce: &n2,
        };
        let mut computer = computer_side(&exchange, &pc, &pc_eph).unwrap();
        let mut device = device_side(&exchange, &phone, &phone_eph).unwrap();
        let sealed = device.seal(b"bonjour");
        assert_eq!(computer.open(&sealed).unwrap(), b"bonjour");
        // Rejoué : refusé.
        assert!(computer.open(&sealed).is_none());
        let mut sealed = computer.seal(b"salut");
        sealed[0] ^= 1;
        assert!(device.open(&sealed).is_none());

        // Un autre téléphone, qui n'a pas la clé durable, n'obtient pas les mêmes clés.
        let intruder = new_secret();
        let mut wrong = device_side(&exchange, &intruder, &phone_eph).unwrap();
        let mut computer = computer_side(&exchange, &pc, &pc_eph).unwrap();
        assert!(computer.open(&wrong.seal(b"x")).is_none());

        let secret = random::<16>();
        let given = proof(&secret, "associer", &phone_key, &pc_key);
        assert!(proof_matches(
            &secret, "associer", &phone_key, &pc_key, &given
        ));
        assert!(!proof_matches(
            &random::<16>(),
            "associer",
            &phone_key,
            &pc_key,
            &given
        ));
    }
}
