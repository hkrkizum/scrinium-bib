//! Deterministic PDF object graphs for independent viewer checks.

/// Assemble numbered PDF objects, including the classic byte-offset cross-reference table.
pub fn assemble_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        pdf.extend_from_slice(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    let count = objects.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

/// Wrap raw bytes in a PDF stream with an explicit length.
pub fn stream(data: &[u8]) -> Vec<u8> {
    let mut bytes = format!("<< /Length {} >>\nstream\n", data.len()).into_bytes();
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(b"\nendstream");
    bytes
}

/// A text-only report with a magenta locator next to the page-five sentence.
pub fn study(phrase: &str) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 5 /Kids [4 0 R 6 0 R 8 0 R 10 0 R 12 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let last = format!("Enrolled {phrase} today.");
    for (index, text) in ["Introduction", "Background", "Protocol", "Methods", &last]
        .iter()
        .enumerate()
    {
        let mark = if index == 4 {
            "1 0 1 rg 25 264 20 20 re f "
        } else {
            ""
        };
        let content = format!("{mark}0 g BT /F 20 Tf 60 265 Td ({text}) Tj ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 540 380] /Contents {} 0 R /Resources << /Font << /F 3 0 R >> >> >>",
            objects.len()+2
        ).into_bytes());
        objects.push(stream(content.as_bytes()));
    }
    assemble_pdf(&objects)
}

/// A one-page image-only report with a solid RGB thumbnail.
pub fn scan() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 240] /Contents 4 0 R /Resources << /XObject << /Scan 5 0 R >> >> >>".to_vec(),
        stream(b"q 180 0 0 180 30 30 cm /Scan Do Q"),
        b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Length 3 >>\nstream\nXYZ\nendstream".to_vec(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn matches_original_pdf_fixtures() {
        for (bytes, expected) in [
            (
                study("120 participants"),
                "9f4066295791c79c827872ad4d632cc6be794a6b1d0516089aac6c8a97363296",
            ),
            (
                study("180 participants"),
                "18b8c2c6f7985a471f3815d71ea4ef5862c424a83a3fc017d005d32d29e867b9",
            ),
            (
                scan(),
                "8acc8b05b2609c94f10d486194e6611aaa3c678f683278002236f6b76f40021f",
            ),
        ] {
            assert_eq!(
                data_encoding::HEXLOWER.encode(&Sha256::digest(&bytes)),
                expected
            );
        }
    }
}
