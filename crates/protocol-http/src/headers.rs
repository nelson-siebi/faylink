use faylink_domain::DownloadError;
use reqwest::{
    header::{HeaderMap, HeaderName, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, ETAG},
    Url,
};
use sha2::{Digest, Sha256};

pub(crate) fn unique(headers: &HeaderMap, name: HeaderName) -> Result<Option<&str>, DownloadError> {
    let mut values = headers.get_all(name).iter();
    let first = values
        .next()
        .map(|v| v.to_str().map_err(|_| DownloadError::InvalidResponse))
        .transpose()?;
    if values.next().is_some() {
        return Err(DownloadError::InvalidResponse);
    }
    Ok(first)
}

fn integer(value: &str) -> Result<u64, DownloadError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DownloadError::InvalidResponse);
    }
    value.parse().map_err(|_| DownloadError::InvalidResponse)
}

pub(crate) fn content_length(h: &HeaderMap) -> Result<Option<u64>, DownloadError> {
    unique(h, CONTENT_LENGTH)?.map(integer).transpose()
}

pub(crate) fn content_range(h: &HeaderMap) -> Result<(u64, u64, u64), DownloadError> {
    let value = unique(h, CONTENT_RANGE)?.ok_or(DownloadError::InvalidResponse)?;
    let (bounds, total) = value
        .strip_prefix("bytes ")
        .and_then(|v| v.split_once('/'))
        .ok_or(DownloadError::InvalidResponse)?;
    let (start, end) = bounds
        .split_once('-')
        .ok_or(DownloadError::InvalidResponse)?;
    let (start, end, total) = (integer(start)?, integer(end)?, integer(total)?);
    if start > end || end >= total {
        return Err(DownloadError::InvalidResponse);
    }
    Ok((start, end, total))
}

pub(crate) fn identity_encoding(h: &HeaderMap) -> Result<(), DownloadError> {
    if unique(h, CONTENT_ENCODING)?.is_some_and(|v| !v.eq_ignore_ascii_case("identity")) {
        return Err(DownloadError::InvalidResponse);
    }
    Ok(())
}

fn valid_etag(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    bytes.len() >= 2
        && bytes.len() <= 1024
        && bytes[0] == b'"'
        && bytes[bytes.len() - 1] == b'"'
        && bytes[1..bytes.len() - 1]
            .iter()
            .all(|&b| b == 0x21 || (0x23..=0x7e).contains(&b))
}

pub(crate) fn strong_etag(h: &HeaderMap) -> Result<Option<&str>, DownloadError> {
    let Some(tag) = unique(h, ETAG)? else {
        return Ok(None);
    };
    Ok(valid_etag(tag).then_some(tag))
}

/// Hash full canonical URL (including query) and representation metadata.
/// The URL is not returned or logged; signed-link renewal is intentionally not supported.
pub(crate) fn identity_token(url: &Url, total: Option<u64>, tag: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"faylink-http-v1\0");
    hash.update(url.as_str().as_bytes());
    hash.update([0]);
    match total {
        Some(n) => {
            hash.update([1]);
            hash.update(n.to_be_bytes());
        }
        None => hash.update([0]),
    }
    hash.update(tag.as_bytes());
    format!("v1:{}:{:x}:{tag}", scope(url), hash.finalize())
}

fn scope(url: &Url) -> String {
    format!("{:x}", Sha256::digest(url.as_str().as_bytes()))
}

pub(crate) fn token_etag<'a>(url: &Url, token: &'a str) -> Result<&'a str, DownloadError> {
    let (origin, rest) = token
        .strip_prefix("v1:")
        .and_then(|v| v.split_once(':'))
        .ok_or(DownloadError::SourceChanged)?;
    let (digest, tag) = rest.split_once(':').ok_or(DownloadError::SourceChanged)?;
    if origin != scope(url)
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || !valid_etag(tag)
    {
        return Err(DownloadError::SourceChanged);
    }
    Ok(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn strict_range_parser() {
        let mut h = HeaderMap::new();
        for invalid in [
            "bytes 2-1/10",
            "bytes 1-10/10",
            "bytes 0-0/*",
            "bytes +0-0/10",
            "bytes 0-0/18446744073709551616",
        ] {
            h.insert(CONTENT_RANGE, HeaderValue::from_str(invalid).unwrap());
            assert_eq!(content_range(&h), Err(DownloadError::InvalidResponse));
        }
        h.insert(CONTENT_RANGE, HeaderValue::from_static("bytes 0-0/10"));
        assert_eq!(content_range(&h), Ok((0, 0, 10)));
        h.append(CONTENT_RANGE, HeaderValue::from_static("bytes 0-0/10"));
        assert!(content_range(&h).is_err());
    }

    #[test]
    fn validator_scopes_url_length_and_etag() {
        let a = Url::parse("https://example.org/a?secret=abc").unwrap();
        let b = Url::parse("https://example.org/b?secret=abc").unwrap();
        let token = identity_token(&a, Some(100), "\"same\"");
        assert!(!token.contains("secret"));
        assert_eq!(token_etag(&a, &token), Ok("\"same\""));
        assert_ne!(token, identity_token(&a, Some(101), "\"same\""));
        assert_ne!(token, identity_token(&b, Some(100), "\"same\""));
        assert!(token_etag(&a, "v1:bad:W/\"weak\"").is_err());
        assert_eq!(token_etag(&b, &token), Err(DownloadError::SourceChanged));
    }
}
