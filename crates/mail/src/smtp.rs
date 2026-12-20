//! Remise d'un mail au serveur d'envoi.

use crate::oauth::Secret;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use maildowze_core::{Address, Password, Server};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};

use crate::session::{Connector, Failure, Protocol, Stream, within};

#[derive(Debug)]
pub enum Refusal {
    /// Pas de réseau, ou serveur injoignable.
    Unreachable,
    /// Refus passager du serveur.
    Later(String),
    /// Inutile de réessayer sans l'utilisateur.
    Never(String),
    /// La connexion a coupé au dernier moment : le mail est peut-être parti.
    Unsure,
}

impl From<Failure> for Refusal {
    fn from(_: Failure) -> Self {
        Self::Unreachable
    }
}

struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        self.lines.join(" ")
    }

    /// `what` : ce que le serveur refuse, en mots simples.
    fn accept(self, what: &str) -> Result<Self, Refusal> {
        match self.code {
            200..400 => Ok(self),
            400..500 => Err(Refusal::Later(format!("{what} ({})", self.text()))),
            _ => Err(Refusal::Never(format!("{what} ({})", self.text()))),
        }
    }
}

pub struct Post {
    stream: BufReader<Stream>,
    /// Ce que le serveur annonce savoir faire.
    abilities: Vec<String>,
}

impl Post {
    /// Se connecte et s'identifie.
    pub async fn open(
        connector: &Connector,
        server: &Server,
        username: &str,
        password: &Password,
    ) -> Result<Self, Refusal> {
        let stream = connector.reach(server, Protocol::Smtp).await?;
        let mut post = Self {
            stream: BufReader::new(stream),
            abilities: Vec::new(),
        };
        if server.security == maildowze_core::Security::Tls {
            post.read(30)
                .await?
                .accept("Le serveur d'envoi refuse la connexion")?;
        }
        // Le vrai nom de l'ordinateur ne regarde pas les destinataires.
        let hello = post.ask("EHLO [127.0.0.1]").await?;
        let hello = hello.accept("Le serveur d'envoi refuse la connexion")?;
        post.abilities = hello.lines.iter().map(|l| l.to_uppercase()).collect();
        let secret = crate::oauth::secret(connector, password)
            .await
            .map_err(|failure| match failure {
                Failure::Refused => Refusal::Never(
                    "Le service a retiré l'accès. Reconnecte la boîte dans « Gérer les boîtes »."
                        .into(),
                ),
                _ => Refusal::Unreachable,
            })?;
        post.sign_in(username, &secret).await?;
        Ok(post)
    }

    fn ability(&self, name: &str) -> Option<&str> {
        self.abilities.iter().find_map(|line| {
            let rest = line.strip_prefix(name)?;
            (rest.is_empty() || rest.starts_with([' ', '='])).then(|| rest.trim_start())
        })
    }

    async fn sign_in(&mut self, username: &str, secret: &Secret) -> Result<(), Refusal> {
        let methods = self.ability("AUTH").unwrap_or_default().to_owned();
        let has = |name: &str| methods.split([' ', '=']).any(|m| m == name);
        let password = match secret {
            Secret::Password(password) => password,
            Secret::Token(token) => {
                let line = crate::oauth::smtp_line(username, token);
                let mut reply = self.ask(&format!("AUTH XOAUTH2 {line}")).await?;
                // Un refus arrive d'abord comme une question, à laquelle on répond à vide.
                if reply.code == 334 {
                    reply = self.ask("").await?;
                }
                return match reply.code {
                    235 => Ok(()),
                    400..500 => Err(Refusal::Later(reply.text())),
                    _ => Err(Refusal::Never(
                        "Le serveur d'envoi refuse l'accès donné par la page du service.".into(),
                    )),
                };
            }
        };
        let reply = if has("PLAIN") || !has("LOGIN") {
            let secret = STANDARD.encode(format!("\0{username}\0{}", password.0));
            self.ask(&format!("AUTH PLAIN {secret}")).await?
        } else {
            let mut reply = self.ask("AUTH LOGIN").await?;
            for part in [username, &password.0] {
                if reply.code == 334 {
                    reply = self.ask(&STANDARD.encode(part)).await?;
                }
            }
            reply
        };
        match reply.code {
            235 => Ok(()),
            400..500 => Err(Refusal::Later(reply.text())),
            _ => Err(Refusal::Never(
                "Le serveur d'envoi refuse l'adresse ou le mot de passe.".into(),
            )),
        }
    }

    pub async fn deliver(
        &mut self,
        from: &Address,
        to: &[Address],
        raw: &[u8],
    ) -> Result<(), Refusal> {
        let limit = self.ability("SIZE").and_then(|s| s.parse::<usize>().ok());
        if let Some(limit) = limit.filter(|l| *l > 0 && raw.len() > *l) {
            return Err(Refusal::Never(format!(
                "Trop lourd pour ta boîte : {} Mo au maximum, pièces jointes comprises.",
                // Le transport en texte grossit les fichiers d'un tiers environ.
                limit * 73 / 100 / 1_000_000
            )));
        }
        let mut options = String::new();
        if !std::iter::once(from)
            .chain(to)
            .all(|a| a.to_string().is_ascii())
        {
            if self.ability("SMTPUTF8").is_none() {
                return Err(Refusal::Never(
                    "Ta boîte n'accepte pas les adresses accentuées.".into(),
                ));
            }
            options.push_str(" SMTPUTF8");
        }
        self.ask(&format!("MAIL FROM:<{from}>{options}"))
            .await?
            .accept("Le serveur refuse ton adresse d'envoi")?;
        for address in to {
            self.ask(&format!("RCPT TO:<{address}>"))
                .await?
                .accept(&format!("{address} n'est pas acceptée"))?;
        }
        self.ask("DATA")
            .await?
            .accept("Le serveur refuse ce message")?;
        let body = stuffed(raw);
        let written = within(600, async {
            self.stream.write_all(&body).await?;
            self.stream.flush().await
        })
        .await;
        // Le point final n'est pas passé : le serveur n'a pas pu accepter ce mail.
        written?;
        match self.read(300).await {
            Ok(reply) => reply.accept("Le serveur refuse ce message").map(|_| ()),
            Err(_) => Err(Refusal::Unsure),
        }
    }

    pub async fn close(mut self) {
        let _ = within(5, async {
            self.stream.write_all(b"QUIT\r\n").await?;
            self.stream.flush().await
        })
        .await;
    }

    async fn ask(&mut self, line: &str) -> Result<Reply, Failure> {
        within(30, async {
            self.stream
                .write_all(format!("{line}\r\n").as_bytes())
                .await?;
            self.stream.flush().await
        })
        .await?;
        self.read(60).await
    }

    async fn read(&mut self, seconds: u64) -> Result<Reply, Failure> {
        within(seconds, read_reply(&mut self.stream)).await
    }
}

async fn read_reply(stream: &mut (impl AsyncReadExt + Unpin)) -> Result<Reply, Failure> {
    let unexpected = || Failure::Garbled("Réponse inattendue du serveur d'envoi".into());
    let mut lines = Vec::new();
    loop {
        let line = crate::session::read_line(stream).await?;
        let line = line.trim_end();
        let code = line.get(..3).and_then(|c| c.parse().ok());
        let code = code.ok_or_else(unexpected)?;
        lines.push(line.get(4..).unwrap_or_default().to_owned());
        if line.as_bytes().get(3) != Some(&b'-') {
            return Ok(Reply { code, lines });
        }
        if lines.len() > 200 {
            return Err(unexpected());
        }
    }
}

/// Prépare un mail pour le transport : une ligne « . » seule en annonce la fin.
fn stuffed(raw: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(raw.len() + raw.len() / 50 + 8);
    for line in raw.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            body.push(b'.');
        }
        let content = line.strip_suffix(b"\n").unwrap_or(line);
        body.extend_from_slice(content.strip_suffix(b"\r").unwrap_or(content));
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b".\r\n");
    body
}

/// Demande le chiffrement au serveur d'envoi avant d'échanger quoi que ce soit.
pub async fn start_tls(
    mut stream: tokio::net::TcpStream,
) -> Result<tokio::net::TcpStream, Failure> {
    let refused = || Failure::Network("Ce serveur ne propose pas de connexion chiffrée".into());
    if read_reply(&mut stream).await?.code != 220 {
        return Err(refused());
    }
    stream.write_all(b"EHLO [127.0.0.1]\r\n").await?;
    let hello = read_reply(&mut stream).await?;
    if !hello
        .lines
        .iter()
        .any(|l| l.eq_ignore_ascii_case("STARTTLS"))
    {
        return Err(refused());
    }
    stream.write_all(b"STARTTLS\r\n").await?;
    if read_reply(&mut stream).await?.code != 220 {
        return Err(refused());
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_point_seul_ne_coupe_pas_le_message() {
        assert_eq!(stuffed(b"a\r\n.\r\n..b\n"), b"a\r\n..\r\n...b\r\n.\r\n");
        assert_eq!(stuffed(b"sans fin"), b"sans fin\r\n.\r\n");
    }

    #[tokio::test]
    async fn une_reponse_sur_plusieurs_lignes_se_lit_en_entier() {
        let mut text: &[u8] = b"250-exemple.ch\r\n250-SIZE 100\r\n250 AUTH PLAIN\r\n220 suite\r\n";
        let reply = read_reply(&mut text).await.unwrap();
        assert_eq!((reply.code, reply.lines.len()), (250, 3));
        assert!(read_reply(&mut &b"n'importe quoi\r\n"[..]).await.is_err());
    }
}
