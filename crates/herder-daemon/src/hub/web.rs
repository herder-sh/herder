//! Plain HTTP transport for the artifact viewer hostname. Ingress terminates HTTPS.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};
use std::{convert::Infallible, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use super::artifacts::Artifacts;
use super::chat::{Chat, MAX_FORM_BYTES};
use super::edits::Edits;
use super::preview::{self, Format};
use super::sign_in::SignIn;
use crate::config::HubWebConfig;

/// What the web listener serves, as owners change it while the hub runs.
#[derive(Default)]
pub(crate) struct WebState {
    /// The published artifacts, while publishing is on; hosts' connections watch it.
    pub(super) artifacts: tokio::sync::watch::Sender<Option<Arc<Artifacts>>>,
    /// Artifact edit requests, routed to the requesters' hosts; set once publishing is
    /// first on.
    pub(super) edits: OnceLock<Arc<Edits>>,
    /// The browser sign-in and artifact chat pages, for the public URL in effect while
    /// publishing is on; the chat holds the sign-in.
    pages: RwLock<Option<Arc<Chat>>>,
    /// Tokens of HTTPS checks under way: `/healthz?check=<token>` answers with the token.
    checks: Mutex<HashSet<String>>,
}

impl WebState {
    /// The published artifacts, while publishing is on.
    pub(super) fn artifacts(&self) -> Option<Arc<Artifacts>> {
        self.artifacts.borrow().clone()
    }

    /// The artifact chat pages, while publishing is on.
    pub(super) fn chat(&self) -> Option<Arc<Chat>> {
        self.pages
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The browser sign-in pages, while publishing is on.
    pub(super) fn sign_in(&self) -> Option<Arc<SignIn>> {
        self.chat().map(|chat| Arc::clone(&chat.sign_in))
    }

    /// Serves the sign-in and chat pages of `chat`, or none.
    pub(super) fn set_pages(&self, chat: Option<Arc<Chat>>) {
        *self.pages.write().unwrap_or_else(PoisonError::into_inner) = chat;
    }

    /// Lets `/healthz` echo `token` until the returned guard drops.
    pub(super) fn expect_check(self: &Arc<Self>, token: String) -> CheckGuard {
        self.checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(token.clone());
        CheckGuard {
            state: Arc::clone(self),
            token,
        }
    }

    fn checking(&self, token: &str) -> bool {
        self.checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(token)
    }
}

/// An HTTPS check under way; ends it when dropped.
pub(super) struct CheckGuard {
    state: Arc<WebState>,
    token: String,
}

impl Drop for CheckGuard {
    fn drop(&mut self) {
        self.state
            .checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.token);
    }
}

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
    state: Arc<WebState>,
    shutdown: CancellationToken,
) {
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let shutdown = shutdown.clone();
                    let state = Arc::clone(&state);
                    tokio::spawn(async move {
                        let mut http = http1::Builder::new();
                        http.timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(10))
                            .keep_alive(false);
                        tokio::select! {
                            () = shutdown.cancelled() => {}
                            result = http.serve_connection(TokioIo::new(stream), service_fn(move |request| route(request, Arc::clone(&state)))) => {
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
    state: Arc<WebState>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let mut response = Response::new(Full::default());
    let chat = state.chat();
    let chat_of = match request.uri().path().split('/').collect::<Vec<_>>()[..] {
        ["", "a", id, "chat"] => Some(id.to_owned()),
        _ => None,
    };
    if let Some(chat) = &chat
        && let Some(id) = chat_of
    {
        let (parts, body) = request.into_parts();
        let body = match Limited::new(body, MAX_FORM_BYTES).collect().await {
            Ok(body) => body.to_bytes(),
            Err(_) => {
                *response.status_mut() = StatusCode::PAYLOAD_TOO_LARGE;
                return Ok(response);
            }
        };
        let query = parts.uri.query().unwrap_or("");
        return Ok(chat
            .respond(&parts.method, &id, query, &parts.headers, &body)
            .await);
    }
    *response.status_mut() = match (request.uri().path(), request.method()) {
        ("/sign-in" | "/sign-out", _) if let Some(sign_in) = state.sign_in() => {
            let (parts, _) = request.into_parts();
            let now = herder_protocol::Timestamp::now();
            match tokio::task::spawn_blocking(move || {
                sign_in.respond(&parts.method, parts.uri.path(), &parts.headers, now)
            })
            .await
            {
                Ok(response) => return Ok(response),
                Err(err) => warn!("browser sign-in stopped: {err}"),
            }
            StatusCode::INTERNAL_SERVER_ERROR
        }
        ("/healthz", &Method::GET | &Method::HEAD) => {
            // An owner's HTTPS check: the token proves the answer came from this hub.
            if let Some(token) = request
                .uri()
                .query()
                .and_then(|query| query.strip_prefix("check="))
                .filter(|token| state.checking(token))
            {
                *response.body_mut() = Full::new(Bytes::from(token.to_owned()));
            }
            StatusCode::OK
        }
        ("/healthz", _) => {
            response.headers_mut().insert(
                hyper::header::ALLOW,
                hyper::header::HeaderValue::from_static("GET, HEAD"),
            );
            StatusCode::METHOD_NOT_ALLOWED
        }
        (path, &Method::GET | &Method::HEAD) if path.starts_with("/a/") => {
            if let Some(artifacts) = state.artifacts() {
                let query = request.uri().query().unwrap_or("");
                let head = request.method() == Method::HEAD;
                // Only a signed-in browser gets the chat; anyone else sees the artifact alone.
                let chat = chat.is_some_and(|chat| {
                    chat.sign_in
                        .person(request.headers(), herder_protocol::Timestamp::now())
                        .is_some()
                });
                match artifact_response(&artifacts, path, query, head, chat).await {
                    Ok(response) => return Ok(response),
                    Err(err) => warn!("reading a web artifact failed: {err:#}"),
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

/// The surface and control colors of every herder web page, after HerderKit's Theme.swift.
pub(super) const THEME: &str = r":root{
  color-scheme:light;
  --canvas:#f2f2f7;--pane:#e8e8ed;--card:#fff;--raised:#e5e5ea;
  --stroke:#e5e5ea;--stroke-strong:#d4d4d4;--text:#1d1d1f;--secondary:#6e6e73;
  --accent:#007aff;--accent-subtle:#e8f1fe;
  font:15px/1.45 system-ui,sans-serif;
}
@media(prefers-color-scheme:dark) {
  :root{
    color-scheme:dark;
    --canvas:#161616;--pane:#1c1c1c;--card:#262626;--raised:#3a3a3a;
    --stroke:#363636;--stroke-strong:#474747;--text:#ececec;--secondary:#9a9a9a;
    --accent:#0a84ff;--accent-subtle:#1b2a3d;
  }
}";

/// The herder mark, as the web pages show it.
pub(super) const MARK: &str = include_str!("../../../../site/favicon.svg");

async fn artifact_response(
    artifacts: &Artifacts,
    path: &str,
    query: &str,
    head: bool,
    chat: bool,
) -> Result<Response<Full<Bytes>>> {
    use hyper::header::{
        CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE,
    };

    let (id, version) = match path.split('/').collect::<Vec<_>>().as_slice() {
        ["", "a", id] => (*id, None),
        ["", "a", id, "v", version] => (*id, Some(*version)),
        _ => return Ok(not_found()),
    };
    let Some((content, versions)) = artifacts.get(id, version).await? else {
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
    let params: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let view = params
        .iter()
        .find(|(key, _)| key == "view")
        .map(|(_, value)| value.as_str());
    // The chat beside the preview stays open as the person moves between views and versions.
    let chat_open = chat && params.iter().any(|(key, _)| key == "chat");
    let (keep, also_keep) = if chat_open {
        ("?chat", "&amp;chat")
    } else {
        ("", "")
    };
    let format = Format::of(content.file.attachment.name.as_deref());
    let mut response = Response::builder()
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .header(CACHE_CONTROL, "no-store");
    let bytes = match view {
        Some("preview") if let Some(format) = format => {
            let preview = preview::render(format, &content.title, content.file.data.0);
            response = response
                .header(CONTENT_TYPE, preview.content_type)
                .header(CONTENT_SECURITY_POLICY, preview.csp);
            preview.body
        }
        Some("download") => {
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
                let selected = if record.version.version_id.as_str() == exact {
                    " aria-current='page'"
                } else {
                    ""
                };
                list.push_str(&format!(
                    "<li><a href='/a/{id}/v/{id_version}{keep}'{selected}>Version {number}</a></li>"
                ));
            }
            let is_preview = format.is_some() && view != Some("code");
            let panel = if is_preview {
                format!(
                    "<iframe title='Artifact preview' sandbox='allow-scripts' src='{exact_url}?view=preview'></iframe>"
                )
            } else {
                format!(
                    "<pre>{}</pre>",
                    escape(&String::from_utf8_lossy(&content.file.data.0))
                )
            };
            let panel = if chat_open {
                let from =
                    version.map_or_else(String::new, |version| format!("?v={}", escape(version)));
                format!(
                    "<div class='split'>{panel}<iframe class='chat' title='Chat' src='/a/{id}/chat{from}'></iframe></div>"
                )
            } else {
                panel
            };
            let here = match version {
                Some(_) => exact_url.clone(),
                None => format!("/a/{id}"),
            };
            let chat_link = match (chat, chat_open, is_preview || format.is_none()) {
                (false, ..) => String::new(),
                (true, true, true) => format!("<a href='{here}' aria-current='page'>Chat</a>"),
                (true, true, false) => {
                    format!("<a href='{here}?view=code' aria-current='page'>Chat</a>")
                }
                (true, false, true) => format!("<a href='{here}?chat'>Chat</a>"),
                (true, false, false) => format!("<a href='{here}?view=code&amp;chat'>Chat</a>"),
            };
            // On a phone the chat takes the preview's place, so no view shows as current.
            let body_class = if chat_open { " class='chat-open'" } else { "" };
            let tabs = if format.is_some() {
                let (preview_current, code_current) = if is_preview {
                    (" aria-current='page'", "")
                } else {
                    ("", " aria-current='page'")
                };
                format!(
                    "<nav class='views' aria-label='Artifact view'><a href='{exact_url}{keep}'{preview_current}>Preview</a><a href='{exact_url}?view=code{also_keep}'{code_current}>Code</a></nav>"
                )
            } else {
                "<nav class='views' aria-label='Artifact view'><span aria-current='page'>Code</span></nav>".to_owned()
            };
            format!(r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · herder</title>
<style>
{THEME}
*{{box-sizing:border-box}}
body{{margin:0;display:grid;grid-template-rows:auto minmax(0,1fr);height:100dvh;background:var(--canvas);color:var(--text)}}
header{{display:flex;align-items:center;gap:14px;min-height:44px;padding:0 12px;border-bottom:1px solid var(--stroke);background:var(--pane)}}
.identity{{display:flex;align-items:center;gap:10px;min-width:0}}
.mark{{display:flex;flex:none;width:24px;height:24px;overflow:hidden;border-radius:4px}}
.mark svg{{display:block;width:100%;height:100%}}
h1{{font-size:13px;font-weight:600;line-height:1.35;margin:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}
.views,.actions{{display:flex;align-items:center;flex:none}}
.views{{border-left:1px solid var(--stroke-strong);padding-left:6px}}
.actions{{margin-left:auto}}
a,summary,.views span{{display:flex;align-items:center;justify-content:center;min-height:42px;padding:0 9px;font-size:13px;color:var(--text);text-decoration:none;white-space:nowrap}}
.views a{{color:var(--secondary)}}
.views [aria-current=page]{{color:var(--text);font-weight:600;box-shadow:inset 0 -2px var(--accent)}}
a:hover:not([aria-current=page]),summary:hover{{background:var(--raised)}}
:focus-visible{{outline:2px solid var(--accent);outline-offset:-2px}}
details{{position:relative}} summary{{cursor:pointer;gap:8px;list-style:none}} summary::-webkit-details-marker{{display:none}}
summary::after{{content:'';width:5px;height:5px;border-right:1px solid currentColor;border-bottom:1px solid currentColor;transform:rotate(45deg);margin-top:-3px}}
ul{{position:absolute;right:0;top:calc(100% + 1px);z-index:1;min-width:152px;max-height:50vh;overflow:auto;background:var(--card);border:1px solid var(--stroke-strong);border-radius:4px;padding:3px;margin:0;list-style:none}}
ul a{{justify-content:flex-start}}
ul [aria-current=page]{{background:var(--accent-subtle)}}
main{{min-width:0;min-height:0;overflow:hidden;background:var(--card)}}
iframe{{display:block;width:100%;height:100%;border:0;background:white}}
.split{{display:grid;grid-template-columns:minmax(0,1fr) 360px;height:100%}}
.split .chat{{border-left:1px solid var(--stroke);background:var(--card)}}
.actions [aria-current=page]{{font-weight:600;box-shadow:inset 0 -2px var(--accent)}}
pre{{height:100%;margin:0;padding:16px;overflow:auto;white-space:pre-wrap;overflow-wrap:anywhere;font:13px/1.6 ui-monospace,monospace}}
@media(max-width:600px) {{
  header{{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:0 8px;padding:0 8px}}
  .identity{{grid-column:1/-1;min-height:36px;padding:0 4px;border-bottom:1px solid var(--stroke)}}
  .views{{border-left:0;padding-left:0}}
  a,summary,.views span{{min-height:44px;padding:0 8px}}
  pre{{padding:14px}}
  .split{{grid-template-columns:1fr}}
  .chat-open .views [aria-current=page]{{color:var(--secondary);font-weight:400;box-shadow:none}}
  .split>:first-child{{display:none}}
  .split .chat{{border-left:0}}
}}
</style></head><body{body_class}><header>
<div class="identity"><span class="mark" role="img" aria-label="herder">{MARK}</span><h1>{title}</h1></div>
{tabs}
<nav class="actions" aria-label="Artifact actions">
{chat_link}<details><summary>Versions</summary><ul><li><a href='/a/{id}{keep}'>Latest</a></li>{list}</ul></details>
<a href='{exact_url}?view=download'>Download</a></nav>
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

pub(super) fn escape(value: &str) -> String {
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
        let disk = || {
            super::super::artifact_storage::open(&crate::config::ArtifactStorage::Disk, tmp.path())
                .unwrap()
        };
        let artifacts = Artifacts::open(tmp.path(), disk(), origin.clone(), None).unwrap();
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
                    false,
                )
                .await
                .unwrap();
            assert_eq!(url, format!("https://web.example.com/a/{id}"));
        }
        drop(artifacts);
        let artifacts = Arc::new(Artifacts::open(tmp.path(), disk(), origin, None).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        // With a chat, the viewer opens it beside the preview and keeps it open across views.
        let body = |response: Response<Full<Bytes>>| async move {
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            String::from_utf8(bytes.to_vec()).unwrap()
        };
        let path = format!("/a/{id}/v/{first}");
        let closed = artifact_response(&artifacts, &path, "", false, true)
            .await
            .unwrap();
        let closed = body(closed).await;
        assert!(closed.contains(&format!("<a href='{path}?chat'>Chat</a>")));
        assert!(!closed.contains("class='chat'"));
        let open = artifact_response(&artifacts, &path, "chat", false, true)
            .await
            .unwrap();
        let open = body(open).await;
        assert!(open.contains(&format!("src='/a/{id}/chat?v={first}'")));
        assert!(open.contains(&format!("href='{path}?view=code&amp;chat'")));
        let without = artifact_response(&artifacts, &path, "chat", false, false)
            .await
            .unwrap();
        let without = body(without).await;
        assert!(!without.contains("Chat"));
        let state = Arc::new(WebState::default());
        state.artifacts.send_replace(Some(artifacts));
        let task = tokio::spawn(serve(listener, state, shutdown.clone()));
        let latest = request(addr, "GET", &format!("/a/{id}")).await;
        assert!(latest.contains("sandbox='allow-scripts'"));
        assert!(latest.contains("&lt;Report&gt;"));
        assert!(latest.contains("Version 2"));
        let latest_source = request(addr, "GET", &format!("/a/{id}?view=code")).await;
        assert!(latest_source.contains("&lt;p&gt;Updated&lt;/p&gt;"));
        let exact = request(addr, "GET", &format!("/a/{id}/v/{first}?view=preview")).await;
        assert!(exact.contains(preview::SCRIPTED_CSP));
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

    async fn publish_file(artifacts: &Artifacts, name: &str, data: &[u8]) -> String {
        use herder_protocol::{
            ArtifactId, ArtifactVersion, ArtifactVersionId, Attachment, AttachmentData,
            AttachmentId, Bytes as FileBytes, FILE_MEDIA_TYPE, HostId, SessionId,
        };

        let id = ArtifactId::new(ulid::Ulid::generate().to_string());
        artifacts
            .publish(
                HostId::new("publisher"),
                ArtifactVersion {
                    artifact_id: id.clone(),
                    version_id: ArtifactVersionId::new(ulid::Ulid::generate().to_string()),
                    base_version_id: None,
                },
                name.to_owned(),
                AttachmentData {
                    session_id: SessionId::new("session"),
                    attachment: Attachment {
                        attachment_id: AttachmentId::new("attachment"),
                        media_type: FILE_MEDIA_TYPE.to_owned(),
                        size: data.len() as u64,
                        name: Some(name.to_owned()),
                    },
                    data: FileBytes(data.to_vec()),
                },
                false,
            )
            .await
            .unwrap();
        format!("/a/{id}")
    }

    fn open_artifacts(root: &std::path::Path) -> Arc<Artifacts> {
        std::fs::create_dir(root.join("db")).unwrap();
        let origin = url::Url::parse("https://web.example.com").unwrap();
        let storage =
            super::super::artifact_storage::open(&crate::config::ArtifactStorage::Disk, root)
                .unwrap();
        Arc::new(Artifacts::open(root, storage, origin, None).unwrap())
    }

    #[tokio::test]
    async fn each_format_previews_in_its_sandbox_and_others_show_source() {
        let tmp = tempfile::tempdir().unwrap();
        let artifacts = open_artifacts(tmp.path());
        let cases = [
            (
                "notes.md",
                "# Notes\n\n<b>raw</b>",
                "text/html",
                preview::STATIC_CSP,
                "<h1>Notes</h1>",
            ),
            (
                "logo.svg",
                "<svg xmlns='http://www.w3.org/2000/svg'><circle r='4'/></svg>",
                "image/svg+xml",
                preview::STATIC_CSP,
                "<circle r='4'/>",
            ),
            (
                "App.jsx",
                "export default () => <p>Hi</p>",
                "text/html",
                preview::SCRIPTED_CSP,
                "Sucrase",
            ),
            (
                "App.tsx",
                "export default (): JSX.Element => <p>Hi</p>",
                "text/html",
                preview::SCRIPTED_CSP,
                r#""typescript":true"#,
            ),
        ];
        let mut paths = Vec::new();
        for (name, source, ..) in &cases {
            paths.push(publish_file(&artifacts, name, source.as_bytes()).await);
        }
        paths.push(publish_file(&artifacts, "data.json", b"{\"a\":\"<b>\"}").await);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shutdown = CancellationToken::new();
        let state = Arc::new(WebState::default());
        state.artifacts.send_replace(Some(artifacts));
        let task = tokio::spawn(serve(listener, state, shutdown.clone()));
        for ((name, _, content_type, csp, body), path) in cases.iter().zip(&paths) {
            let viewer = request(addr, "GET", path).await;
            assert!(viewer.contains("sandbox='allow-scripts'"), "{name}");
            let preview = request(addr, "GET", &format!("{path}?view=preview")).await;
            assert!(
                preview.contains(&format!("content-type: {content_type}")),
                "{name}"
            );
            assert!(
                preview.contains(&format!("content-security-policy: {csp}\r\n")),
                "{name}"
            );
            assert!(preview.contains(body), "{name}");
        }
        let json = &paths[4];
        for view in ["", "?view=preview"] {
            let page = request(addr, "GET", &format!("{json}{view}")).await;
            assert!(!page.contains("<iframe"));
            assert!(page.contains("{&quot;a&quot;:&quot;&lt;b&gt;&quot;}"));
        }
        shutdown.cancel();
        task.await.unwrap();
    }

    /// Serves each file in `$PREVIEW_FIXTURES` as an artifact for the browser check in
    /// `design/artifacts/previews/check.cjs`, until the process is killed.
    #[tokio::test]
    #[ignore = "run by the browser check"]
    async fn serve_preview_fixtures() {
        let directory = std::env::var("PREVIEW_FIXTURES").unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let artifacts = open_artifacts(tmp.path());
        let mut paths = serde_json::Map::new();
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let data = std::fs::read(&path).unwrap();
            paths.insert(
                name.clone(),
                publish_file(&artifacts, &name, &data).await.into(),
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        println!(
            "preview fixtures: {}",
            serde_json::json!({ "origin": format!("http://{}", listener.local_addr().unwrap()), "paths": paths })
        );
        let state = Arc::new(WebState::default());
        state.artifacts.send_replace(Some(artifacts));
        serve(listener, state, CancellationToken::new()).await;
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
        let state = Arc::new(WebState::default());
        let check = state.expect_check("token".to_owned());
        let task = tokio::spawn(serve(listener, Arc::clone(&state), shutdown.clone()));
        assert!(
            request(addr, "GET", "/healthz?check=token")
                .await
                .ends_with("\r\n\r\ntoken")
        );
        drop(check);
        assert!(
            request(addr, "GET", "/healthz?check=token")
                .await
                .ends_with("\r\n\r\n")
        );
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
