//! Plain HTTP transport for the artifact viewer hostname. Ingress terminates HTTPS.

use std::{convert::Infallible, sync::Arc, time::Duration};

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

use super::artifacts::Artifacts;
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

pub(super) async fn serve(
    listener: TcpListener,
    artifacts: Option<Arc<Artifacts>>,
    shutdown: CancellationToken,
) {
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let shutdown = shutdown.clone();
                    let artifacts = artifacts.clone();
                    tokio::spawn(async move {
                        let mut http = http1::Builder::new();
                        http.timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(10))
                            .keep_alive(false);
                        tokio::select! {
                            () = shutdown.cancelled() => {}
                            result = http.serve_connection(TokioIo::new(stream), service_fn(move |request| route(request, artifacts.clone()))) => {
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

async fn route(
    request: Request<Incoming>,
    artifacts: Option<Arc<Artifacts>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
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
        (path, &Method::GET | &Method::HEAD) if path.starts_with("/a/") => {
            if let Some(artifacts) = artifacts {
                let view = request.uri().query().unwrap_or("").to_owned();
                let path = path.to_owned();
                let head = request.method() == Method::HEAD;
                match tokio::task::spawn_blocking(move || {
                    artifact_response(&artifacts, &path, &view, head)
                })
                .await
                {
                    Ok(Ok(response)) => return Ok(response),
                    Ok(Err(err)) => warn!("reading a web artifact failed: {err:#}"),
                    Err(err) => warn!("artifact reader stopped: {err}"),
                }
                StatusCode::INTERNAL_SERVER_ERROR
            } else {
                StatusCode::NOT_FOUND
            }
        }
        _ => StatusCode::NOT_FOUND,
    };
    Ok(response)
}

/// Serve preview bytes under a CSP sandbox even when someone opens the preview route directly.
const PREVIEW_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; media-src data: blob:; font-src data:; form-action 'none'; base-uri 'none'";

fn artifact_response(
    artifacts: &Artifacts,
    path: &str,
    view: &str,
    head: bool,
) -> Result<Response<Full<Bytes>>> {
    use hyper::header::{
        CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE,
    };

    let (id, version) = match path.split('/').collect::<Vec<_>>().as_slice() {
        ["", "a", id] => (*id, None),
        ["", "a", id, "v", version] => (*id, Some(*version)),
        _ => return Ok(not_found()),
    };
    let Some((content, versions)) = artifacts.get(id, version)? else {
        return Ok(not_found());
    };
    let exact = match version {
        Some(version) => version,
        None => versions
            .first()
            .context("artifact head has no version")?
            .version
            .version_id
            .as_str(),
    };
    let exact_url = format!("/a/{id}/v/{exact}");
    let html = content.file.attachment.name.as_ref().is_some_and(|name| {
        std::path::Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
    });
    let mut response = Response::builder()
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .header(CACHE_CONTROL, "no-store");
    let bytes = match view {
        "view=preview" if html => {
            response = response
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                .header(CONTENT_SECURITY_POLICY, PREVIEW_CSP);
            content.file.data.0
        }
        "view=download" => {
            response = response
                .header(CONTENT_TYPE, "application/octet-stream")
                .header(CONTENT_DISPOSITION, "attachment");
            content.file.data.0
        }
        _ => {
            response = response.header(CONTENT_TYPE, "text/html; charset=utf-8")
                .header(CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; frame-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
            let title = escape(&content.title);
            let mut list = String::new();
            for (index, record) in versions.iter().enumerate() {
                let number = versions.len() - index;
                let id_version = escape(record.version.version_id.as_str());
                list.push_str(&format!(
                    "<li><a href='/a/{id}/v/{id_version}'>Version {number}</a></li>"
                ));
            }
            let panel = if html && view != "view=code" {
                format!(
                    "<iframe title='Artifact preview' sandbox='allow-scripts' src='{exact_url}?view=preview'></iframe>"
                )
            } else {
                format!(
                    "<pre>{}</pre>",
                    escape(&String::from_utf8_lossy(&content.file.data.0))
                )
            };
            format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · herder</title>
<style>
:root{{color-scheme:light dark;font:15px system-ui}} *{{box-sizing:border-box}}
body{{margin:0;display:grid;grid-template-rows:auto 1fr;height:100dvh;background:Canvas;color:CanvasText}}
header{{display:flex;flex-wrap:wrap;gap:12px 20px;align-items:center;padding:12px 18px;border-bottom:1px solid GrayText}}
h1{{margin:0;font-size:1rem;overflow-wrap:anywhere;flex:1 1 11rem}} nav{{display:flex;gap:16px;flex-wrap:wrap}}
a{{color:LinkText}} iframe{{width:100%;height:100%;border:0;background:white}}
main{{min-height:0}} pre{{height:100%;margin:0;padding:16px;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere}}
details{{position:relative}} ul{{position:absolute;right:0;min-width:9rem;z-index:1;background:Canvas;border:1px solid GrayText;padding:12px 24px;margin-top:8px}}
</style></head><body><header><h1>{title}</h1>
<nav aria-label="Artifact"><a href='{exact_url}'>Preview</a>
<a href='{exact_url}?view=code'>Code</a><a href='{exact_url}?view=download'>Download</a>
<details><summary>Versions</summary><ul><li><a href='/a/{id}'>Latest</a></li>{list}</ul></details></nav>
</header><main>{panel}</main></body></html>"#).into_bytes()
        }
    };
    Ok(response.body(if head {
        Full::default()
    } else {
        Full::new(Bytes::from(bytes))
    })?)
}

fn not_found() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::default());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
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
    async fn published_html_remains_available_without_the_publisher() {
        use herder_protocol::{
            ArtifactId, ArtifactVersion, ArtifactVersionId, Attachment, AttachmentData,
            AttachmentId, Bytes as FileBytes, FILE_MEDIA_TYPE, HostId, SessionId,
        };

        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("db")).unwrap();
        let origin = url::Url::parse("https://web.example.com").unwrap();
        let artifacts = Artifacts::open(tmp.path(), origin.clone()).unwrap();
        let id = ArtifactId::new(ulid::Ulid::generate().to_string());
        let first = ArtifactVersionId::new(ulid::Ulid::generate().to_string());
        let second = ArtifactVersionId::new(ulid::Ulid::generate().to_string());
        let host = HostId::new("publisher");
        for (version_id, base_version_id, html) in [
            (
                first.clone(),
                None,
                "<script>document.body.textContent='Original'</script>",
            ),
            (second, Some(first.clone()), "<p>Updated</p>"),
        ] {
            let url = artifacts
                .publish(
                    host.clone(),
                    ArtifactVersion {
                        artifact_id: id.clone(),
                        version_id,
                        base_version_id,
                    },
                    "<Report>".to_owned(),
                    AttachmentData {
                        session_id: SessionId::new("session"),
                        attachment: Attachment {
                            attachment_id: AttachmentId::new("attachment"),
                            media_type: FILE_MEDIA_TYPE.to_owned(),
                            size: html.len() as u64,
                            name: Some("report.html".to_owned()),
                        },
                        data: FileBytes(html.as_bytes().to_vec()),
                    },
                )
                .unwrap();
            assert_eq!(url, format!("https://web.example.com/a/{id}"));
        }
        drop(artifacts);
        let artifacts = Arc::new(Artifacts::open(tmp.path(), origin).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve(listener, Some(artifacts), shutdown.clone()));
        let latest = request(addr, "GET", &format!("/a/{id}")).await;
        assert!(latest.contains("sandbox='allow-scripts'"));
        assert!(latest.contains("&lt;Report&gt;"));
        assert!(latest.contains("Version 2"));
        let latest_source = request(addr, "GET", &format!("/a/{id}?view=code")).await;
        assert!(latest_source.contains("&lt;p&gt;Updated&lt;/p&gt;"));
        let exact = request(addr, "GET", &format!("/a/{id}/v/{first}?view=preview")).await;
        assert!(exact.contains(PREVIEW_CSP));
        assert!(exact.contains("<script>document.body.textContent='Original'</script>"));
        let attachment = request(addr, "GET", &format!("/a/{id}/v/{first}?view=download")).await;
        assert!(attachment.contains("content-disposition: attachment"));
        assert!(
            request(addr, "GET", "/a/invalid")
                .await
                .starts_with("HTTP/1.1 404")
        );
        shutdown.cancel();
        task.await.unwrap();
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
        let task = tokio::spawn(serve(listener, None, shutdown.clone()));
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
