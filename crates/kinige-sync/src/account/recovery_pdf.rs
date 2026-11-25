//! One printable page of recovery words, saved before the prepared credential request can be sent.

use super::{AccountError, SecretBytes, Words};
use std::io::{self, Write};
use std::path::Path;

/// Save to the path confirmed in the save dialog. The temporary file and its contents are private.
pub fn save_recovery_pdf(path: &Path, phrase: &SecretBytes) -> Result<(), AccountError> {
    // A recovery phrase fits in fewer than one thousand bytes, including whitespace.
    if phrase.len() > 1024 {
        return Err(AccountError::RecoverySave);
    }
    let text = std::str::from_utf8(phrase.as_slice()).map_err(|_| AccountError::RecoverySave)?;
    let words = Words::parse(text)?;
    let pdf = render(&words).map_err(|_| AccountError::RecoverySave)?;
    let parent = path
        .parent()
        .filter(|dir| dir.is_absolute())
        .ok_or(AccountError::RecoverySave)?;
    persist(parent, path, &pdf).map_err(|_| AccountError::RecoverySave)
}

fn persist(parent: &Path, path: &Path, pdf: &SecretBytes) -> io::Result<()> {
    let mut staging = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    staging.write_all(pdf.as_slice())?;
    staging.as_file().sync_all()?;
    staging.persist(path)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

fn render(words: &Words) -> io::Result<SecretBytes> {
    let mut labels = Vec::with_capacity(2048);
    labels.extend_from_slice(
        b"BT /F1 20 Tf 54 744 Td (Kinige) Tj /F1 14 Tf 0 -29 Td (Recovery words) Tj\n",
    );
    for (index, word) in words.phrase().split_ascii_whitespace().enumerate() {
        // Words::parse limits the content to the ASCII BIP-39 English list, so it has no PDF escapes.
        writeln!(labels, "0 -22 Td ({}. {word}) Tj", index + 1)?;
    }
    labels.extend_from_slice(b"ET\n");
    let labels = SecretBytes::new(labels);

    let mut pdf = Vec::with_capacity(4096);
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(5);
    for object in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ] {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", offsets.len())?;
    }
    offsets.push(pdf.len());
    writeln!(pdf, "5 0 obj\n<< /Length {} >>\nstream", labels.len())?;
    pdf.extend_from_slice(labels.as_slice());
    pdf.extend_from_slice(b"endstream\nendobj\n");
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(pdf, "{offset:010} 00000 n ")?;
    }
    writeln!(
        pdf,
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )?;
    Ok(SecretBytes::new(pdf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recovery_kit_is_private_and_the_xref_points_to_every_object() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("synthetic.pdf");
        let words = Words::generate().unwrap();
        save_recovery_pdf(&path, &SecretBytes::new(words.phrase().as_bytes().to_vec())).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        for (index, word) in words.phrase().split_ascii_whitespace().enumerate() {
            assert!(text.contains(&format!("({}. {word}) Tj", index + 1)));
        }
        let xref: usize = text
            .split("startxref\n")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let table = text.get(xref..).unwrap();
        assert!(table.starts_with("xref\n0 6\n"));
        for (index, entry) in table.lines().skip(3).take(5).enumerate() {
            let offset: usize = entry.get(..10).unwrap().parse().unwrap();
            assert!(
                text.get(offset..)
                    .unwrap()
                    .starts_with(&format!("{} 0 obj\n", index + 1))
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(
            save_recovery_pdf(
                &folder.path().join("invalid.pdf"),
                &SecretBytes::new(b") /JS ".to_vec())
            )
            .is_err()
        );
        assert!(!folder.path().join("invalid.pdf").exists());
    }
}
