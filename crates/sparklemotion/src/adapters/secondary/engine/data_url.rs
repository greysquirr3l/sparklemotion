//! `data:` URLs, decoded in place so no loader is involved.
//!
//! The URL text is measured before anything is decoded, so the work and the output are both
//! bounded by the `max_data_url_bytes` limit.

/// Why a `data:` URL could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DataUrlError {
    /// There is no `,` between the media type and the data.
    NoComma,
    /// The data is not valid base64.
    BadBase64,
}

/// Decodes the part of a `data:` URL after the scheme: `[<mediatype>][;base64],<data>`.
pub(super) fn decode(after_scheme: &str) -> Result<Vec<u8>, DataUrlError> {
    let (head, data) = after_scheme.split_once(',').ok_or(DataUrlError::NoComma)?;
    let is_base64 = head
        .rsplit(';')
        .next()
        .is_some_and(|last| last.trim().eq_ignore_ascii_case("base64"));
    let raw = percent_decode(data.as_bytes());
    if is_base64 {
        base64_decode(&raw)
    } else {
        Ok(raw)
    }
}

fn hex(b: u8) -> Option<u8> {
    char::from(b)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

fn percent_decode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while let Some(&b) = input.get(i) {
        let escaped = (b == b'%')
            .then(|| {
                let hi = hex(*input.get(i + 1)?)?;
                let lo = hex(*input.get(i + 2)?)?;
                Some((hi << 4) | lo)
            })
            .flatten();
        if let Some(byte) = escaped {
            out.push(byte);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    out
}

const fn sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Lenient base64: ASCII whitespace is skipped, padding is optional, and both alphabets are
/// accepted, as in the URL standard's forgiving decoder.
fn base64_decode(input: &[u8]) -> Result<Vec<u8>, DataUrlError> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3 + 3);
    let mut acc = 0_u32;
    let mut bits = 0_u32;
    let mut count = 0_usize;
    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let v = sextet(b).ok_or(DataUrlError::BadBase64)?;
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        count += 1;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).map_err(|_| DataUrlError::BadBase64)?);
        }
    }
    if count % 4 == 1 {
        return Err(DataUrlError::BadBase64);
    }
    Ok(out)
}
