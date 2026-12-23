//! OAuth 2.0 for native apps (RFC 8252): system browser, PKCE S256, random `state`,
//! one-shot listener on 127.0.0.1 with a random port, timeout and cancellation.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use medalcraft_core::{Error, Result};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

fn random_token(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| Error::backend(format!("OS randomness: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

impl Pkce {
    pub fn generate() -> Result<Self> {
        let verifier = random_token(32)?; // 43 chars, within RFC 7636 limits
        Ok(Self {
            challenge: challenge_for(&verifier),
            verifier,
        })
    }
}

pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn new_state() -> Result<String> {
    random_token(16)
}

/// Percent-encode a query component (RFC 3986 unreserved characters kept).
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h << 4 | l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(k), decode(v))
        })
        .collect()
}

pub struct LoopbackListener {
    listener: TcpListener,
    pub redirect_uri: String,
}

const PAGE_OK: &str = "<!doctype html><meta charset=utf-8><title>MedalCraft</title>\
<body style=\"font-family:sans-serif;background:#0e1015;color:#e8eaf0;text-align:center;padding-top:15vh\">\
<h2>MedalCraft połączono z kontem.</h2><p>Możesz zamknąć tę kartę.</p></body>";
const PAGE_ERR: &str = "<!doctype html><meta charset=utf-8><title>MedalCraft</title>\
<body style=\"font-family:sans-serif;background:#0e1015;color:#e8eaf0;text-align:center;padding-top:15vh\">\
<h2>Logowanie nie powiodło się.</h2><p>Wróć do MedalCraft i spróbuj ponownie.</p></body>";

impl LoopbackListener {
    pub async fn bind() -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            redirect_uri: format!("http://127.0.0.1:{port}"),
        })
    }

    /// Wait for the redirect, verify `state`, return the authorization code.
    pub async fn wait_for_code(
        self,
        expected_state: &str,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> Result<String> {
        match self.wait(expected_state, "code", timeout, cancel).await? {
            Answer::Accepted(mut params) => params
                .remove("code")
                .ok_or_else(|| Error::PermissionDenied("missing authorization code".into())),
            Answer::Denied(e) => Err(Error::PermissionDenied(format!(
                "authorization denied: {e}"
            ))),
            Answer::Forged => Err(Error::PermissionDenied(
                "OAuth state mismatch; sign-in rejected".into(),
            )),
            Answer::TimedOut => Err(Error::PermissionDenied("sign-in timed out".into())),
        }
    }

    /// Wait for a request with `key` or `error` and check its `state`.
    /// Unrelated requests (favicon, probes) are answered and ignored.
    pub async fn wait(
        self,
        expected_state: &str,
        key: &str,
        timeout: Duration,
        cancel: CancellationToken,
    ) -> Result<Answer> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let accept = tokio::select! {
                _ = cancel.cancelled() => return Err(Error::Cancelled),
                _ = tokio::time::sleep_until(deadline) => return Ok(Answer::TimedOut),
                a = self.listener.accept() => a?,
            };
            let (mut stream, _) = accept;
            let mut buf = vec![0u8; 8192];
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
                .await
                .map_err(|_| Error::Network("loopback request timed out".into()))??;
            let request = String::from_utf8_lossy(&buf[..n]);
            let target = request
                .lines()
                .next()
                .and_then(|l| l.strip_prefix("GET "))
                .and_then(|l| l.split_whitespace().next())
                .unwrap_or("");
            let query = target.split_once('?').map_or("", |(_, q)| q);
            let mut params = parse_query(query);
            if !params.contains_key(key) && !params.contains_key("error") {
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                continue;
            }
            let answer = if params.get("state").map(String::as_str) != Some(expected_state) {
                Answer::Forged
            } else if let Some(e) = params.remove("error") {
                Answer::Denied(e)
            } else {
                Answer::Accepted(params)
            };
            let (status, body) = match answer {
                Answer::Accepted(_) => ("200 OK", PAGE_OK),
                _ => ("400 Bad Request", PAGE_ERR),
            };
            let page = format!(
                "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(page.as_bytes()).await;
            let _ = stream.shutdown().await;
            return Ok(answer);
        }
    }
}

/// What the browser brought back.
#[derive(Debug)]
pub enum Answer {
    Accepted(HashMap<String, String>),
    Denied(String),
    Forged,
    TimedOut,
}

/// The browser of the user.
pub fn open_browser(url: &str) -> Result<()> {
    // Tests must not touch that browser. Only builds for development know the variable.
    #[cfg(debug_assertions)]
    if let Some(file) = std::env::var_os("MEDALCRAFT_TEST_BROWSER") {
        return Ok(std::fs::write(file, url)?);
    }
    open::that_detached(url).map_err(|e| Error::backend(format!("cannot open the browser: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_example() {
        // Appendix B of RFC 7636.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let p = Pkce::generate().unwrap();
        assert_eq!(p.verifier.len(), 43);
        assert_ne!(new_state().unwrap(), new_state().unwrap());
    }

    #[test]
    fn query_encoding_round_trips() {
        let q = parse_query("code=4%2F0Ab%20x&state=a+b&empty");
        assert_eq!(q["code"], "4/0Ab x");
        assert_eq!(q["state"], "a b");
        assert_eq!(q["empty"], "");
        assert_eq!(encode("a b/c?"), "a%20b%2Fc%3F");
    }

    async fn hit(uri: &str, path_and_query: &str) -> String {
        let addr = uri.trim_start_matches("http://");
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(format!("GET {path_and_query} HTTP/1.1\r\nHost: {addr}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out).await;
        out
    }

    #[tokio::test]
    async fn listener_accepts_matching_state_and_ignores_noise() {
        let l = LoopbackListener::bind().await.unwrap();
        let uri = l.redirect_uri.clone();
        let task = tokio::spawn(async move {
            l.wait_for_code("st", Duration::from_secs(5), CancellationToken::new())
                .await
        });
        let noise = hit(&uri, "/favicon.ico").await;
        assert!(noise.starts_with("HTTP/1.1 404"));
        let page = hit(&uri, "/?state=st&code=abc").await;
        assert!(page.starts_with("HTTP/1.1 200"));
        assert_eq!(task.await.unwrap().unwrap(), "abc");
    }

    #[tokio::test]
    async fn listener_rejects_state_mismatch_and_honours_cancel() {
        let l = LoopbackListener::bind().await.unwrap();
        let uri = l.redirect_uri.clone();
        let task = tokio::spawn(async move {
            l.wait_for_code("expected", Duration::from_secs(5), CancellationToken::new())
                .await
        });
        let page = hit(&uri, "/?state=evil&code=abc").await;
        assert!(page.starts_with("HTTP/1.1 400"));
        assert!(matches!(
            task.await.unwrap(),
            Err(Error::PermissionDenied(_))
        ));

        let l = LoopbackListener::bind().await.unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            l.wait_for_code("x", Duration::from_secs(5), cancel).await,
            Err(Error::Cancelled)
        ));
    }
}
