//! PGP/MIME encryption of a finished email, as Seerr's openpgpEncrypt: the body
//! and its content headers are encrypted to the person's key, and signed with
//! the server's key when one is set under Settings > Notifications > Email.

use pgp::composed::{
    ArmorOptions, Deserializable, MessageBuilder, SignedPublicKey, SignedSecretKey,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::types::{Password, PublicKeyTrait};

const DELIMITER: &str = "\r\n\r\n";

fn is_content_header(lines: &[&str]) -> bool {
    lines.first().is_some_and(|l| {
        let lower = l.to_ascii_lowercase();
        lower.starts_with("content-type:") || lower.starts_with("content-transfer-encoding:")
    })
}

/// `signing` is the armored private key and its password; both must be set to sign
pub fn encrypt_email(
    message: &[u8],
    public_key: &str,
    signing: (&str, &str),
) -> anyhow::Result<Vec<u8>> {
    let (key, _) = SignedPublicKey::from_string(public_key)?;
    let text = String::from_utf8_lossy(message).into_owned();
    let mut parts: Vec<&str> = text.split(DELIMITER).collect();
    let header = parts.remove(0);

    let mut email_headers: Vec<Vec<&str>> = Vec::new();
    let mut content_headers: Vec<Vec<&str>> = Vec::new();
    let mut previous: Vec<&str> = Vec::new();
    for (i, line) in header.split("\r\n").enumerate() {
        if i == 0 || line.starts_with(char::is_whitespace) {
            previous.push(line);
        } else {
            let done = std::mem::replace(&mut previous, vec![line]);
            if is_content_header(&done) {
                content_headers.push(done)
            } else {
                email_headers.push(done)
            }
        }
    }
    if !previous.is_empty() {
        if is_content_header(&previous) {
            content_headers.push(previous)
        } else {
            email_headers.push(previous)
        }
    }

    let boundary = format!("nm_{}", {
        use rand::RngCore;
        let mut bytes = [0u8; 14];
        rand::rng().fill_bytes(&mut bytes);
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    });
    let email_raw = format!(
        "{}\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\";\r\n boundary=\"{boundary}\"\r\nContent-Description: OpenPGP encrypted message\r\nContent-Transfer-Encoding: 7bit",
        email_headers
            .iter()
            .map(|l| l.join("\r\n"))
            .collect::<Vec<_>>()
            .join("\r\n")
    );
    let content_raw = content_headers
        .iter()
        .map(|l| l.join("\r\n"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let inner = format!("{content_raw}{DELIMITER}{}", parts.join(DELIMITER));

    let mut rng = rand08::thread_rng();
    let secret = if !signing.0.trim().is_empty() && !signing.1.is_empty() {
        Some(SignedSecretKey::from_string(signing.0)?.0)
    } else {
        None
    };
    let mut builder = MessageBuilder::from_bytes("", inner.into_bytes());
    if let Some(secret) = &secret {
        builder.sign(
            &secret.primary_key,
            Password::from(signing.1),
            HashAlgorithm::Sha256,
        );
    }
    let mut builder = builder.seipd_v1(&mut rng, SymmetricKeyAlgorithm::AES256);
    let mut targets = 0;
    for sub in key
        .public_subkeys
        .iter()
        .filter(|s| s.key.is_encryption_key())
    {
        builder.encrypt_to_key(&mut rng, &sub.key)?;
        targets += 1;
    }
    if targets == 0 {
        if !key.primary_key.is_encryption_key() {
            anyhow::bail!("the key has no part that can encrypt");
        }
        builder.encrypt_to_key(&mut rng, &key.primary_key)?;
    }
    let encrypted = builder.to_armored_string(&mut rng, ArmorOptions::default())?;

    let body = format!(
        "--{boundary}\r\nContent-Type: application/pgp-encrypted\r\nContent-Transfer-Encoding: 7bit\r\n\r\nVersion: 1\r\n\r\n--{boundary}\r\nContent-Type: application/octet-stream; name=encrypted.asc\r\nContent-Disposition: inline; filename=encrypted.asc\r\nContent-Transfer-Encoding: 7bit\r\n\r\n{encrypted}\r\n--{boundary}--\r\n"
    );
    Ok(format!("{email_raw}{DELIMITER}{body}").into_bytes())
}

#[cfg(test)]
mod tests {
    /// Run with PGP_TEST_DIR holding pub.asc and sec.asc (password "signpass")
    /// to write an encrypted email to that folder for checking with gpg.
    #[test]
    fn encrypts_an_email_when_keys_are_given() {
        let Ok(dir) = std::env::var("PGP_TEST_DIR") else {
            return;
        };
        let dir = std::path::Path::new(&dir);
        let public = std::fs::read_to_string(dir.join("pub.asc")).unwrap();
        let secret = std::fs::read_to_string(dir.join("sec.asc")).unwrap();
        let mail = "From: Seerr <a@b.c>\r\nTo: x@y.z\r\nSubject: Hi\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 7bit\r\n\r\nHello there\r\n";
        let out = super::encrypt_email(mail.as_bytes(), &public, (&secret, "signpass")).unwrap();
        std::fs::write(dir.join("out.eml"), &out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("From: Seerr <a@b.c>\r\nTo: x@y.z\r\nSubject: Hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted"));
        assert!(text.contains("-----BEGIN PGP MESSAGE-----"));
    }
}
