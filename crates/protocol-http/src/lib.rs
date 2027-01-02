//! HTTP adapter for explicitly authorized local downloads.
//! Redirects, proxies, authentication and remote-worker SSRF policy are not implemented.
mod headers;
mod stream;

use faylink_contracts::{
    ByteStream, Cancellation, PortFuture, ProtocolAdapter, SourceMetadata, SourceRef,
    TransferRequest,
};
use faylink_domain::DownloadError;
use headers::{
    content_length, content_range, identity_encoding, identity_token, strong_etag, token_etag,
    unique,
};
use reqwest::{
    header::{
        HeaderValue, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_RANGE, IF_MATCH, IF_RANGE, RANGE,
    },
    Client, Response, StatusCode, Url,
};
use std::time::Duration;
use stream::HttpStream;

#[derive(Debug, Clone, Copy)]
pub struct HttpPolicy {
    pub connect_timeout: Duration,
    pub idle_timeout: Duration,
}

impl Default for HttpPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(30),
        }
    }
}

pub struct HttpAdapter {
    client: Client,
    representation_limit: Option<u64>,
    bearer: Option<(Url, HeaderValue)>,
}

impl HttpAdapter {
    pub fn new(policy: HttpPolicy) -> Result<Self, DownloadError> {
        if policy.connect_timeout.is_zero() || policy.idle_timeout.is_zero() {
            return Err(DownloadError::InvalidResponse);
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .retry(reqwest::retry::never())
            .connect_timeout(policy.connect_timeout)
            .read_timeout(policy.idle_timeout)
            .build()
            .map_err(|_| DownloadError::InvalidResponse)?;
        Ok(Self {
            client,
            representation_limit: None,
            bearer: None,
        })
    }

    /// Optional strict per-resource bound. Unknown representation sizes are
    /// rejected rather than relying on a late assembly or disk check.
    pub fn with_representation_limit(mut self, bytes: u64) -> Result<Self, DownloadError> {
        if bytes == 0 {
            return Err(DownloadError::InvalidResponse);
        }
        self.representation_limit = Some(bytes);
        Ok(self)
    }

    fn check_size(&self, size: Option<u64>) -> Result<(), DownloadError> {
        if self
            .representation_limit
            .is_some_and(|max| size.is_none_or(|value| value > max))
        {
            return Err(DownloadError::InvalidResponse);
        }
        Ok(())
    }

    /// One exact HTTPS resource only. No redirect, proxy, or credential logging.
    pub fn with_bearer(mut self, source: &SourceRef, token: &str) -> Result<Self, DownloadError> {
        let value = source.expose_to_adapter();
        let url = source_url(source)?;
        if value.len() > 4096
            || !value.is_ascii()
            || !value.starts_with("https://")
            || value.contains(['?', '#', '\\'])
            || value.bytes().any(|b| b <= 32 || b == 127)
            || value[8..]
                .split('/')
                .next()
                .is_some_and(|v| v.contains('@'))
            || url.scheme() != "https"
            || url.query().is_some()
            || token.is_empty()
            || token.len() > 4096
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
        {
            return Err(DownloadError::Permission);
        }
        let mut header = HeaderValue::from_bytes(format!("Bearer {token}").as_bytes())
            .map_err(|_| DownloadError::Permission)?;
        header.set_sensitive(true);
        self.bearer = Some((url, header));
        Ok(self)
    }

    fn get(&self, url: &Url) -> Result<reqwest::RequestBuilder, DownloadError> {
        let builder = self.client.get(url.clone());
        match &self.bearer {
            Some((allowed, value)) if allowed == url => {
                Ok(builder.header(AUTHORIZATION, value.clone()))
            }
            Some(_) => Err(DownloadError::Permission),
            None => Ok(builder),
        }
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        cancel: &Cancellation,
    ) -> Result<Response, DownloadError> {
        cancel.check()?;
        let response = request
            .send()
            .await
            .map_err(|_| DownloadError::TransientNetwork)?;
        cancel.check()?;
        Ok(response)
    }

    async fn probe_inner(
        &self,
        source: &SourceRef,
        cancel: &Cancellation,
    ) -> Result<SourceMetadata, DownloadError> {
        let url = source_url(source)?;
        // HEAD and Accept-Ranges are not evidence of actual range support.
        let response = self
            .send(
                self.get(&url)?
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, "bytes=0-0"),
                cancel,
            )
            .await?;
        match response.status() {
            StatusCode::PARTIAL_CONTENT => {
                identity_encoding(response.headers())?;
                let (start, end, total) = content_range(response.headers())?;
                self.check_size(Some(total))?;
                if start != 0
                    || end != 0
                    || content_length(response.headers())?.is_some_and(|n| n != 1)
                {
                    return Err(DownloadError::InvalidResponse);
                }
                let etag = strong_etag(response.headers())?;
                let validator = etag.map(|tag| identity_token(&url, Some(total), tag));
                let mut stream = HttpStream::new(response, Some(1));
                let mut byte = [0];
                if stream.read(&mut byte, cancel).await? != 1
                    || stream.read(&mut byte, cancel).await? != 0
                {
                    return Err(DownloadError::InvalidResponse);
                }
                Ok(SourceMetadata {
                    byte_len: Some(total),
                    range_supported: true,
                    strong_validator: validator,
                })
            }
            StatusCode::OK => {
                identity_encoding(response.headers())?;
                if unique(response.headers(), CONTENT_RANGE)?.is_some() {
                    return Err(DownloadError::InvalidResponse);
                }
                let size = content_length(response.headers())?;
                self.check_size(size)?;
                let validator =
                    strong_etag(response.headers())?.map(|tag| identity_token(&url, size, tag));
                // A fresh sequential request must begin at offset zero; never reuse this body.
                Ok(SourceMetadata {
                    byte_len: size,
                    range_supported: false,
                    strong_validator: validator,
                })
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                if unique(response.headers(), CONTENT_RANGE)? == Some("bytes */0") {
                    return Ok(SourceMetadata {
                        byte_len: Some(0),
                        range_supported: false,
                        strong_validator: None,
                    });
                }
                Err(DownloadError::InvalidResponse)
            }
            status => Err(status_error(status, response.headers())),
        }
    }

    async fn open_inner(
        &self,
        request: TransferRequest<'_>,
        cancel: &Cancellation,
    ) -> Result<Box<dyn ByteStream>, DownloadError> {
        let url = source_url(request.source)?;
        let mut builder = self.get(&url)?.header(ACCEPT_ENCODING, "identity");
        if let Some(range) = request.range {
            let expected = request
                .expected_validator
                .ok_or(DownloadError::SourceChanged)?;
            let tag = token_etag(&url, expected)?;
            let (start, end) = range.http_bounds();
            builder = builder
                .header(RANGE, format!("bytes={start}-{end}"))
                .header(IF_RANGE, tag);
        } else if let Some(expected) = request.expected_validator {
            builder = builder.header(IF_MATCH, token_etag(&url, expected)?);
        }
        let response = self.send(builder, cancel).await?;
        let size = match (request.range, response.status()) {
            (Some(range), StatusCode::PARTIAL_CONTENT) => {
                identity_encoding(response.headers())?;
                let (start, end, total) = content_range(response.headers())?;
                self.check_size(Some(total))?;
                if (start, end) != range.http_bounds()
                    || content_length(response.headers())?.is_some_and(|n| n != range.byte_len())
                {
                    return Err(DownloadError::InvalidResponse);
                }
                let etag = strong_etag(response.headers())?.ok_or(DownloadError::SourceChanged)?;
                if request.expected_validator
                    != Some(identity_token(&url, Some(total), etag).as_str())
                {
                    return Err(DownloadError::SourceChanged);
                }
                Some(range.byte_len())
            }
            (Some(_), StatusCode::OK) => {
                // Never treat a full body as the requested partial range.
                // The caller must explicitly re-probe and choose a new sequential transfer.
                let tag = strong_etag(response.headers())?;
                let size = content_length(response.headers())?;
                self.check_size(size)?;
                if tag.map(|t| identity_token(&url, size, t)).as_deref()
                    != request.expected_validator
                {
                    return Err(DownloadError::SourceChanged);
                }
                return Err(DownloadError::RangeUnsupported);
            }
            (Some(_), StatusCode::RANGE_NOT_SATISFIABLE) => {
                return Err(DownloadError::SourceChanged)
            }
            (None, StatusCode::OK) => {
                identity_encoding(response.headers())?;
                if unique(response.headers(), CONTENT_RANGE)?.is_some() {
                    return Err(DownloadError::InvalidResponse);
                }
                let size = content_length(response.headers())?;
                self.check_size(size)?;
                if let Some(expected) = request.expected_validator {
                    let tag =
                        strong_etag(response.headers())?.ok_or(DownloadError::SourceChanged)?;
                    if identity_token(&url, size, tag) != expected {
                        return Err(DownloadError::SourceChanged);
                    }
                }
                size
            }
            (_, status) => return Err(status_error(status, response.headers())),
        };
        Ok(Box::new(HttpStream::new(response, size)))
    }
}

impl ProtocolAdapter for HttpAdapter {
    fn origin_key(&self, source: &SourceRef) -> Result<String, DownloadError> {
        Ok(source_url(source)?.origin().ascii_serialization())
    }

    fn probe<'a>(
        &'a self,
        source: &'a SourceRef,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, SourceMetadata> {
        Box::pin(self.probe_inner(source, cancel))
    }

    fn open<'a>(
        &'a self,
        request: TransferRequest<'a>,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, Box<dyn ByteStream>> {
        Box::pin(self.open_inner(request, cancel))
    }
}

/// A manually authorized session link: HTTPS only, strong syntax checks,
/// no userinfo, fragments or control characters. Never return the URL in errors.
pub fn validate_session_url(value: &str) -> Result<(), DownloadError> {
    if value.len() > 4096
        || !value.is_ascii()
        || !value.starts_with("https://")
        || !value.contains('?')
        || value.contains(['#', '\\'])
        || value.bytes().any(|b| b <= 32 || b == 127)
    {
        return Err(DownloadError::Permission);
    }
    if value[8..]
        .split(['/', '?'])
        .next()
        .is_some_and(|authority| authority.contains('@'))
    {
        return Err(DownloadError::Permission);
    }
    let source = SourceRef::new(value.to_owned())?;
    let url = source_url(&source)?;
    if url.scheme() != "https" || url.query().is_none() {
        return Err(DownloadError::Permission);
    }
    Ok(())
}

fn source_url(source: &SourceRef) -> Result<Url, DownloadError> {
    let mut url =
        Url::parse(source.expose_to_adapter()).map_err(|_| DownloadError::SourceUnavailable)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(DownloadError::UnsupportedProtocol);
    }
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(DownloadError::Permission);
    }
    url.set_fragment(None);
    Ok(url)
}

fn status_error(status: StatusCode, headers: &reqwest::header::HeaderMap) -> DownloadError {
    if matches!(status.as_u16(), 429 | 503) {
        match unique(headers, reqwest::header::RETRY_AFTER) {
            Ok(Some(value)) if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                return value
                    .parse::<u64>()
                    .map(|seconds| DownloadError::RetryAfter(Duration::from_secs(seconds)))
                    .unwrap_or(DownloadError::RetryDeferred);
            }
            // Never ignore an unsupported or malformed server-directed delay.
            Ok(Some(_)) | Err(_) => return DownloadError::RetryDeferred,
            Ok(None) => {}
        }
    }
    match status.as_u16() {
        300..=399 => DownloadError::RedirectUnsupported,
        401 | 407 => DownloadError::AuthenticationRequired,
        403 => DownloadError::Permission,
        404 | 410 => DownloadError::SourceUnavailable,
        412 => DownloadError::SourceChanged,
        408 | 429 | 500..=599 => DownloadError::TransientNetwork,
        _ => DownloadError::InvalidResponse,
    }
}

#[cfg(test)]
mod session_url_tests {
    use super::validate_session_url;

    #[test]
    fn session_urls_require_https_without_userinfo() {
        assert!(validate_session_url("https://example.org/file?token=test").is_ok());
        for value in [
            "http://example.org/file?token=test",
            "https://user:pass@example.org/file?token=test",
            "https://@example.org/file?token=test",
            "https://example.org/file?token=test#fragment",
            "https://example.org/file",
            "https://example.org/file?x=\n",
        ] {
            assert!(validate_session_url(value).is_err());
        }
    }
}

#[cfg(test)]
mod bearer_tests {
    use super::*;

    #[tokio::test]
    async fn credential_is_sensitive_and_scoped_to_exact_https_resource() {
        let source = SourceRef::new("https://example.org/file".to_owned()).unwrap();
        let adapter = HttpAdapter::new(HttpPolicy::default())
            .unwrap()
            .with_bearer(&source, "fixture-token")
            .unwrap();
        let request = adapter
            .get(&Url::parse("https://example.org/file").unwrap())
            .unwrap()
            .build()
            .unwrap();
        let value = request.headers().get(AUTHORIZATION).unwrap();
        assert!(value.is_sensitive());
        assert_eq!(value.to_str().unwrap(), "Bearer fixture-token");
        assert!(adapter
            .get(&Url::parse("https://example.org/other").unwrap())
            .is_err());
        for invalid in [
            "http://example.org/file",
            "https://example.org/file?secret=x",
            "https://example.org/file#fragment",
            "https://user@example.org/file",
        ] {
            let input = SourceRef::new(invalid.to_owned()).unwrap();
            assert!(HttpAdapter::new(HttpPolicy::default())
                .unwrap()
                .with_bearer(&input, "fixture-token")
                .is_err());
        }
        assert!(HttpAdapter::new(HttpPolicy::default())
            .unwrap()
            .with_bearer(&source, "invalid\r\nheader")
            .is_err());
    }
}
