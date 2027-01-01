//! Outgoing requests fail with the same words Seerr's (axios on Node) do,
//! because those words reach people in error messages and logs:
//! "connect ECONNREFUSED 127.0.0.1:7878", "timeout of 10000ms exceeded",
//! "Request failed with status code 404".

use std::error::Error as _;
use std::fmt;
use std::net::ToSocketAddrs;
use std::time::Duration;

/// A failed request, worded as Node words it
#[derive(Debug)]
pub struct NodeError {
    pub message: String,
    /// Node's error code, such as ECONNREFUSED
    pub code: Option<&'static str>,
    /// The HTTP status, when the server answered
    pub status: Option<u16>,
    pub inner: reqwest::Error,
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.inner)
    }
}

impl NodeError {
    pub fn is_timeout(&self) -> bool {
        self.inner.is_timeout()
    }
}

/// The address Node puts in connection errors: the IP and port it dialled
fn dialled(url: Option<&reqwest::Url>) -> String {
    let Some(url) = url else { return String::new() };
    let host = url
        .host_str()
        .unwrap_or("")
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port = url.port_or_known_default().unwrap_or(80);
    let ip = if host.parse::<std::net::IpAddr>().is_ok() {
        host
    } else {
        (host.as_str(), port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
            .map(|a| a.ip().to_string())
            .unwrap_or(host)
    };
    format!("{ip}:{port}")
}

/// Node's words for a failed request
pub fn node_error(e: reqwest::Error, timeout: Option<Duration>) -> NodeError {
    let status = e.status().map(|s| s.as_u16());
    let host = e.url().and_then(|u| u.host_str()).unwrap_or("").to_string();
    let (message, code) = if e.is_timeout() {
        let ms = timeout.map(|t| t.as_millis()).unwrap_or(20_000);
        (format!("timeout of {ms}ms exceeded"), Some("ECONNABORTED"))
    } else if let Some(s) = status {
        (
            format!("Request failed with status code {s}"),
            Some("ERR_BAD_RESPONSE"),
        )
    } else {
        // Look through the causes for what went wrong underneath
        let mut chain = String::new();
        let mut io_kind = None;
        let mut source = e.source();
        while let Some(s) = source {
            chain.push_str(&s.to_string());
            chain.push(' ');
            if let Some(io) = s.downcast_ref::<std::io::Error>() {
                io_kind = Some(io.kind());
            }
            source = s.source();
        }
        let lower = chain.to_lowercase();
        let addr = || dialled(e.url());
        use std::io::ErrorKind::*;
        match io_kind {
            Some(ConnectionRefused) => (
                format!("connect ECONNREFUSED {}", addr()),
                Some("ECONNREFUSED"),
            ),
            Some(ConnectionReset) => ("read ECONNRESET".to_string(), Some("ECONNRESET")),
            Some(TimedOut) => (format!("connect ETIMEDOUT {}", addr()), Some("ETIMEDOUT")),
            Some(HostUnreachable) => (
                format!("connect EHOSTUNREACH {}", addr()),
                Some("EHOSTUNREACH"),
            ),
            Some(NetworkUnreachable) => (
                format!("connect ENETUNREACH {}", addr()),
                Some("ENETUNREACH"),
            ),
            _ if lower.contains("dns error") || lower.contains("failed to lookup address") => {
                if lower.contains("temporary failure") {
                    (format!("getaddrinfo EAI_AGAIN {host}"), Some("EAI_AGAIN"))
                } else {
                    (format!("getaddrinfo ENOTFOUND {host}"), Some("ENOTFOUND"))
                }
            }
            _ if lower.contains("expired") => (
                "certificate has expired".to_string(),
                Some("CERT_HAS_EXPIRED"),
            ),
            _ if lower.contains("notvalidforname") || lower.contains("not valid for name") => (
                format!(
                    "Hostname/IP does not match certificate's altnames: Host: {host}. is not in the cert's altnames"
                ),
                Some("ERR_TLS_CERT_ALTNAME_INVALID"),
            ),
            _ if lower.contains("unknownissuer") || lower.contains("unknown issuer") => (
                "self-signed certificate".to_string(),
                Some("DEPTH_ZERO_SELF_SIGNED_CERT"),
            ),
            _ if lower.contains("connection closed") || lower.contains("incomplete message") => {
                ("socket hang up".to_string(), Some("ECONNRESET"))
            }
            _ => (e.to_string(), None),
        }
    };
    NodeError {
        message,
        code,
        status,
        inner: e,
    }
}

/// `.send_node()` in place of `.send()`: the same request, with Node's words on failure
pub trait SendNode {
    fn send_node(
        self,
    ) -> impl std::future::Future<Output = Result<reqwest::Response, NodeError>> + Send;
}

impl SendNode for reqwest::RequestBuilder {
    async fn send_node(self) -> Result<reqwest::Response, NodeError> {
        let (client, request) = self.build_split();
        let request = request.map_err(|e| node_error(e, None))?;
        let timeout = request.timeout().copied();
        client
            .execute(request)
            .await
            .map_err(|e| node_error(e, timeout))
    }
}

/// `.error_for_status_node()` in place of `.error_for_status()`, with axios's words
pub trait StatusNode: Sized {
    fn error_for_status_node(self) -> Result<reqwest::Response, NodeError>;
}

impl StatusNode for reqwest::Response {
    fn error_for_status_node(self) -> Result<reqwest::Response, NodeError> {
        self.error_for_status().map_err(|e| node_error(e, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refused_connections_read_like_node() {
        let e = reqwest::Client::new()
            .get("http://127.0.0.1:1/x")
            .send_node()
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "connect ECONNREFUSED 127.0.0.1:1");
        assert_eq!(e.code, Some("ECONNREFUSED"));
        // A server that takes the connection and never answers
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let e = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{addr}/x"))
            .timeout(Duration::from_millis(50))
            .send_node()
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "timeout of 50ms exceeded");
    }
}
