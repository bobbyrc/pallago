//! twitch: the real HTTP and keychain behind the `Http` and `Keychain` seams.

use crate::seams::{
    BoxFuture, FetchError, Http, HttpRequest, HttpResponse, Keychain, KeychainError,
};
use std::time::Duration;

/// The keychain's service name; each secret is an account under it.
pub const KEYCHAIN_SERVICE: &str = "pallago";

pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    pub fn new() -> ReqwestHttp {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        ReqwestHttp { client }
    }
}

impl Default for ReqwestHttp {
    fn default() -> Self {
        Self::new()
    }
}

/// Same mapping as `room_link::fetch_error`: unreachable is `Offline`, anything else `BadResponse`.
fn send_error(error: reqwest::Error) -> FetchError {
    if error.is_connect() || error.is_timeout() {
        FetchError::Offline
    } else {
        FetchError::BadResponse
    }
}

impl Http for ReqwestHttp {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, FetchError>> {
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())
                .map_err(|_| FetchError::BadResponse)?;
            let mut builder = self.client.request(method, request.url);
            for (name, value) in request.headers {
                builder = builder.header(name, value);
            }
            if let Some(body) = request.body {
                builder = builder.body(body);
            }
            let response = builder.send().await.map_err(send_error)?;
            let status = response.status().as_u16();
            let body = response.bytes().await.map_err(send_error)?;
            Ok(HttpResponse {
                status,
                body: body.to_vec(),
            })
        })
    }
}

/// The OS keychain through the `keyring` crate.
pub struct OsKeychain;

/// The keychain's own errors can carry the secret (e.g. `BadEncoding`), so only the kind is kept.
fn keychain_error(error: keyring::Error) -> KeychainError {
    match error {
        keyring::Error::NoDefaultStore
        | keyring::Error::NoStorageAccess(_)
        | keyring::Error::PlatformFailure(_) => KeychainError::Unavailable,
        _ => KeychainError::Failed,
    }
}

fn entry(key: &str) -> Result<keyring::Entry, KeychainError> {
    keyring::Entry::new(KEYCHAIN_SERVICE, key).map_err(keychain_error)
}

impl Keychain for OsKeychain {
    fn get(&self, key: &str) -> Result<Option<String>, KeychainError> {
        match entry(key)?.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }
    fn set(&self, key: &str, secret: &str) -> Result<(), KeychainError> {
        entry(key)?.set_password(secret).map_err(keychain_error)
    }
    fn delete(&self, key: &str) -> Result<(), KeychainError> {
        match entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// What the test server saw: method, path, lowercased header names with values, body.
    type Seen = (String, String, Vec<(String, String)>, String);

    /// Reads one HTTP/1.1 request (headers, then Content-Length bytes of body) and answers it.
    async fn serve_once(listener: TcpListener) -> Seen {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let head_end = loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            let mut chunk = [0u8; 1024];
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0, "client closed before sending headers");
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8(buf[..head_end].to_vec()).unwrap();
        let mut lines = head.split("\r\n");
        let mut start = lines.next().unwrap().split(' ');
        let method = start.next().unwrap().to_string();
        let path = start.next().unwrap().to_string();
        let headers: Vec<(String, String)> = lines
            .filter(|line| !line.is_empty())
            .map(|line| {
                let (name, value) = line.split_once(':').unwrap();
                (name.trim().to_ascii_lowercase(), value.trim().to_string())
            })
            .collect();
        let length: usize = headers
            .iter()
            .find(|(name, _)| name == "content-length")
            .map(|(_, value)| value.parse().unwrap())
            .unwrap_or(0);
        while buf.len() < head_end + length {
            let mut chunk = [0u8; 1024];
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0, "client closed before sending the body");
            buf.extend_from_slice(&chunk[..n]);
        }
        let body = String::from_utf8(buf[head_end..head_end + length].to_vec()).unwrap();

        let answer = "HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\n\
                      Content-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
        socket.write_all(answer.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
        (method, path, headers, body)
    }

    #[tokio::test]
    async fn sends_method_headers_and_body_and_reads_the_reply() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/helix/channels", listener.local_addr().unwrap());
        let server = tokio::spawn(serve_once(listener));

        let response = ReqwestHttp::new()
            .send(HttpRequest {
                method: "PATCH",
                url,
                headers: vec![
                    ("Authorization".to_string(), "Bearer t0ken".to_string()),
                    ("Client-Id".to_string(), "client-1".to_string()),
                ],
                body: Some("{\"title\":\"hi\"}".to_string()),
            })
            .await
            .unwrap();

        let (method, path, headers, body) = server.await.unwrap();
        assert_eq!(method, "PATCH");
        assert_eq!(path, "/helix/channels");
        let has = |name: &str, value: &str| headers.iter().any(|(n, v)| n == name && v == value);
        assert!(has("authorization", "Bearer t0ken"), "headers: {headers:?}");
        assert!(has("client-id", "client-1"), "headers: {headers:?}");
        assert_eq!(body, "{\"title\":\"hi\"}");
        assert_eq!(response.status, 202);
        assert_eq!(response.body, b"{\"ok\":true}");
    }

    #[tokio::test]
    async fn nothing_listening_is_offline() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let result = ReqwestHttp::new()
            .send(HttpRequest {
                method: "GET",
                url: format!("http://127.0.0.1:{port}/"),
                headers: Vec::new(),
                body: None,
            })
            .await;

        assert_eq!(result.err(), Some(FetchError::Offline));
    }
}
