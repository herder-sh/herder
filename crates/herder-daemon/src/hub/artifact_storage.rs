//! Where published artifact bytes live: the hub's data directory or a private bucket of an
//! S3-compatible service, both behind [`ObjectStore`].
//!
//! The bucket's keys come from the hub's environment. They go only into request signatures,
//! never into logs or to clients.

use std::{path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use async_trait::async_trait;
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::{Client, connect::HttpConnector};
use hyper_util::rt::TokioExecutor;
use object_store::{
    BackoffConfig, ClientOptions, ObjectStore, RetryConfig,
    aws::AmazonS3Builder,
    client::{
        HttpClient, HttpError, HttpErrorKind, HttpRequest, HttpRequestBody, HttpResponse,
        HttpResponseBody, HttpService,
    },
    local::LocalFileSystem,
};

use crate::config::{ArtifactStorage, S3Storage};

/// The bucket's access key ID, from the hub's environment.
const ACCESS_KEY_ENV: &str = "HERDER_ARTIFACTS_ACCESS_KEY_ID";
/// The bucket's secret access key, from the hub's environment.
const SECRET_KEY_ENV: &str = "HERDER_ARTIFACTS_SECRET_ACCESS_KEY";

/// How long one request to the bucket may take, including its body.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a failing request is retried for. A host waits 30 s for its publication, and
/// its connection takes nothing else meanwhile, so a flaky bucket fails fast instead.
const RETRY_TIMEOUT: Duration = Duration::from_secs(25);

/// The store `storage` names: `artifacts/` under `root` on disk, written durably.
pub(super) fn open(storage: &ArtifactStorage, root: &Path) -> Result<Arc<dyn ObjectStore>> {
    match storage {
        ArtifactStorage::Disk => {
            let directory = root.join("artifacts");
            std::fs::create_dir_all(&directory)
                .with_context(|| format!("creating {}", directory.display()))?;
            Ok(Arc::new(
                LocalFileSystem::new_with_prefix(&directory)?.with_fsync(true),
            ))
        }
        ArtifactStorage::S3(bucket) => {
            let key = |name| {
                std::env::var(name)
                    .ok()
                    .filter(|value| !value.is_empty())
                    .with_context(|| {
                        format!("hub.web.storage of kind \"s3\" needs {name} in the environment")
                    })
            };
            let credentials = Credentials {
                access_key_id: key(ACCESS_KEY_ENV)?,
                secret_access_key: key(SECRET_KEY_ENV)?,
            };
            s3(bucket, credentials)
        }
    }
}

/// Whether the hub's environment holds both of a bucket's keys.
pub(super) fn keys_in_env() -> bool {
    [ACCESS_KEY_ENV, SECRET_KEY_ENV]
        .iter()
        .all(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Keys that sign requests to a bucket.
pub(super) struct Credentials {
    pub(super) access_key_id: String,
    pub(super) secret_access_key: String,
}

/// A client for `bucket`, signing with `credentials` and sending through herder's own TLS.
pub(super) fn s3(bucket: &S3Storage, credentials: Credentials) -> Result<Arc<dyn ObjectStore>> {
    let mut builder = AmazonS3Builder::new()
        .with_bucket_name(&bucket.bucket)
        .with_access_key_id(credentials.access_key_id)
        .with_secret_access_key(credentials.secret_access_key)
        .with_virtual_hosted_style_request(!bucket.path_style)
        // One object at a time: every S3-compatible service takes a plain DELETE, not all
        // take the bulk one.
        .with_disable_bulk_delete(true)
        .with_retry(RetryConfig {
            backoff: BackoffConfig::default(),
            max_retries: 2,
            retry_timeout: RETRY_TIMEOUT,
        })
        .with_http_connector(Connector);
    if let Some(region) = &bucket.region {
        builder = builder.with_region(region);
    }
    if let Some(endpoint) = &bucket.endpoint {
        // A trailing slash would put an empty segment before the bucket name.
        builder = builder
            .with_endpoint(endpoint.as_str().trim_end_matches('/'))
            .with_allow_http(endpoint.scheme() == "http");
    }
    Ok(Arc::new(builder.build().context(
        "cannot set up the artifact bucket from hub.web.storage",
    )?))
}

/// Builds [`Https`] clients for object_store, in place of the reqwest one it would bring.
#[derive(Debug)]
struct Connector;

impl object_store::client::HttpConnector for Connector {
    fn connect(&self, _options: &ClientOptions) -> object_store::Result<HttpClient> {
        // The hub's image has no CA bundle: check the bucket against the web's CAs, as the
        // hub does its other peers.
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = rustls::crypto::ring::default_provider();
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|err| object_store::Error::Generic {
                store: "S3",
                source: Box::new(err),
            })?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_connect_timeout(Some(Duration::from_secs(10)));
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(HttpClient::new(Https(
            Client::builder(TokioExecutor::new()).build(https),
        )))
    }
}

/// Sends object_store's requests with hyper and rustls on ring.
#[derive(Debug)]
struct Https(Client<HttpsConnector<HttpConnector>, HttpRequestBody>);

#[async_trait]
impl HttpService for Https {
    async fn call(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let exchange = async {
            let response = self
                .0
                .request(request)
                .await
                .map_err(|err| HttpError::new(HttpErrorKind::Request, err))?;
            let (parts, body) = response.into_parts();
            // Artifacts are small: read each answer whole, within the request's deadline.
            let body = body
                .collect()
                .await
                .map_err(|err| HttpError::new(HttpErrorKind::Interrupted, err))?
                .to_bytes();
            let body = Full::new(body).map_err(|never| match never {});
            Ok(HttpResponse::from_parts(parts, HttpResponseBody::new(body)))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, exchange)
            .await
            .map_err(|elapsed| HttpError::new(HttpErrorKind::Timeout, elapsed))?
    }
}
