//! Plain HTTP transport for the artifact viewer hostname. Ingress terminates HTTPS.

use std::{convert::Infallible, time::Duration};

use anyhow::{Context, Result};
use http_body_util::Full;
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::config::HubWebConfig;

pub(super) async fn bind(config: Option<&HubWebConfig>) -> Result<Option<TcpListener>> {
    let Some(config) = config else {
        return Ok(None);
    };
    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("binding hub web listener on {}", config.listen))?;
    info!(listen = %listener.local_addr()?, public_url = %config.public_url, "hub web listener bound");
    Ok(Some(listener))
}

pub(super) async fn serve(listener: TcpListener, shutdown: CancellationToken) {
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let shutdown = shutdown.clone();
                    tokio::spawn(async move {
                        let mut http = http1::Builder::new();
                        http.timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(10))
                            .keep_alive(false);
                        tokio::select! {
                            () = shutdown.cancelled() => {}
                            result = http.serve_connection(TokioIo::new(stream), service_fn(route)) => {
                                if let Err(err) = result {
                                    debug!("hub web connection closed: {err}");
                                }
                            }
                        }
                    });
                }
                Err(err) => {
                    warn!("cannot accept hub web connection: {err}");
                    tokio::select! {
                        () = shutdown.cancelled() => break,
                        () = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
            }
        }
    }
}

async fn route(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = match (request.uri().path(), request.method()) {
        ("/healthz", &Method::GET | &Method::HEAD) => StatusCode::OK,
        ("/healthz", _) => {
            response.headers_mut().insert(
                hyper::header::ALLOW,
                hyper::header::HeaderValue::from_static("GET, HEAD"),
            );
            StatusCode::METHOD_NOT_ALLOWED
        }
        _ => StatusCode::NOT_FOUND,
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;
    use crate::Config;

    fn load(toml: &str) -> Result<Config> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("daemon.toml");
        std::fs::write(&path, toml)?;
        Config::load_file(&path)
    }

    #[tokio::test]
    async fn default_and_disabled_configs_do_not_bind() {
        let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
        for toml in [
            "mode = 'hub'".to_owned(),
            format!(
                "mode = 'hub'\n[hub.web]\nlisten = '{}'\npublic_url = 'https://web.example.com'",
                occupied.local_addr().unwrap()
            ),
        ] {
            let config = load(&toml).unwrap();
            assert!(bind(config.hub_web.as_ref()).await.unwrap().is_none());
        }
    }

    #[test]
    fn enabled_config_requires_a_bind_address_and_an_https_origin_on_a_hub() {
        for (toml, error) in [
            ("[hub.web]\nenabled = true", "[hub.web] requires mode"),
            ("mode = 'hub'\n[hub.web]\nenabled = true", "hub.web.listen"),
            (
                "mode = 'hub'\n[hub.web]\nenabled = true\nlisten = '127.0.0.1:0'",
                "hub.web.public_url",
            ),
        ] {
            assert!(load(toml).unwrap_err().to_string().contains(error));
        }
        for url in [
            "http://web.example.com",
            "https:///web.example.com",
            "https://@web.example.com",
            "https://user:pass@web.example.com",
            "https://web.example.com/path",
            "https://web.example.com/.",
            "https://web.example.com?",
            "https://web.example.com#",
            "https://web.example.com:65536",
            "https://web.example.com ",
        ] {
            let toml = format!(
                "mode = 'hub'\n[hub.web]\nenabled = true\nlisten = '127.0.0.1:0'\npublic_url = '{url}'"
            );
            assert!(
                load(&toml)
                    .unwrap_err()
                    .to_string()
                    .contains("hub.web.public_url"),
                "{url}"
            );
        }
    }

    async fn request(addr: SocketAddr, method: &str, path: &str) -> String {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut socket = TcpStream::connect(addr).await.unwrap();
            socket
                .write_all(
                    format!("{method} {path} HTTP/1.1\r\nHost: web.example.com\r\n\r\n").as_bytes(),
                )
                .await
                .unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).await.unwrap();
            response
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn enabled_listener_routes_ingress_health_probes_and_shuts_down() {
        let config = load(
            "mode = 'hub'\n[hub.web]\nenabled = true\nlisten = '127.0.0.1:0'\npublic_url = 'https://WEB.example.com:443'",
        )
        .unwrap();
        let web = config.hub_web.as_ref().unwrap();
        assert_eq!(web.public_url.as_str(), "https://web.example.com/");
        let listener = bind(Some(web)).await.unwrap().unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve(listener, shutdown.clone()));
        for (method, path, status) in [
            ("GET", "/healthz", "200 OK"),
            ("HEAD", "/healthz", "200 OK"),
            ("POST", "/healthz", "405 Method Not Allowed"),
            ("GET", "/", "404 Not Found"),
        ] {
            assert!(
                request(addr, method, path)
                    .await
                    .starts_with(&format!("HTTP/1.1 {status}\r\n"))
            );
        }
        shutdown.cancel();
        task.await.unwrap();
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
