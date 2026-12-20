use std::io::{self, Write};
use std::path::Path;

/// Enregistre un fichier sans jamais en remplacer un autre.
pub fn save(folder: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    for number in 1..1000 {
        let path = folder.join(if number == 1 {
            name.to_owned()
        } else {
            format!("{stem} ({number}){extension}")
        });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                mark_as_received(&path);
                return file.write_all(content);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Signale au système que le fichier vient d'internet : il le vérifie avant de l'ouvrir.
fn mark_as_received(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine"])
            .arg(format!("0083;{now:x};Mail Dowze;"))
            .arg(path)
            .status();
    }
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_fichier_n_en_remplace_jamais_un_autre() {
        let folder = std::env::temp_dir().join(format!("maildowze-dl-{}", std::process::id()));
        save(&folder, "contrat.pdf", b"un").unwrap();
        save(&folder, "contrat.pdf", b"deux").unwrap();
        assert_eq!(std::fs::read(folder.join("contrat.pdf")).unwrap(), b"un");
        assert_eq!(
            std::fs::read(folder.join("contrat (2).pdf")).unwrap(),
            b"deux"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
