//! A hub's web artifacts as its owners administer them: the settings of its `[hub.web]`
//! table, checks of HTTPS and storage, and the artifacts it publishes.
//!
//! Settings come from one of two places, both read by the same validation. When the hub's
//! config file has a `[hub.web]` table, deployment config manages them: owners see and check
//! them but cannot change them from a client. Otherwise owners set them with
//! `set_web_artifacts`, and the hub keeps them in its data directory.
//!
//! The keys of an S3-compatible bucket stay in the hub's environment
//! (`HERDER_ARTIFACTS_ACCESS_KEY_ID` and `HERDER_ARTIFACTS_SECRET_ACCESS_KEY`). No message
//! carries them, and no answer or check result echoes them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ArtifactId, ArtifactVersionId, Timestamp};

/// A hub's web artifact settings: the values of its `[hub.web]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebArtifactSettings {
    /// Whether the hub serves artifact links and takes publications from its hosts. Off
    /// unless turned on; while off, published files stay in their herder threads only.
    pub enabled: bool,
    /// Where the hub's plain HTTP web listener binds, as `ip:port`, for the operator's
    /// HTTPS reverse proxy, tunnel or ingress to reach; required when enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<String>,
    /// The HTTPS origin artifact links start with, such as `https://artifacts.example.com`,
    /// without credentials, path, query or fragment; required when enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    /// Days after publication a version may be dropped, unless it is still its artifact's
    /// latest; at least 1. Versions are kept forever when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_days: Option<u32>,
    /// Where the bytes of published versions are kept.
    #[serde(default)]
    pub storage: WebArtifactStorage,
}

/// Where a hub keeps the bytes of published artifacts: its `[hub.web.storage]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WebArtifactStorage {
    /// Under the hub's data directory.
    #[default]
    Disk,
    /// In a private bucket of an S3-compatible service, such as Cloudflare R2, signed with
    /// keys from the hub's environment.
    S3 {
        /// The bucket.
        bucket: String,
        /// The service's `https` or `http` URL, without credentials, when it is not AWS:
        /// R2's account endpoint, say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endpoint: Option<String>,
        /// The bucket's region; `auto` for R2.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<String>,
        /// Whether the bucket is addressed in the path rather than as a subdomain of
        /// `endpoint`.
        #[serde(default = "path_style")]
        path_style: bool,
    },
}

fn path_style() -> bool {
    true
}

/// A hub's web artifacts, answering `get_web_artifacts` and `set_web_artifacts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebArtifacts {
    /// The settings in effect.
    pub settings: WebArtifactSettings,
    /// Whether deployment config manages the settings: the hub's config file has a
    /// `[hub.web]` table, so `set_web_artifacts` is refused and changes go there.
    pub deployment: bool,
    /// Whether the hub's environment holds both keys for an S3-compatible bucket. Their
    /// values never leave the hub.
    pub storage_keys: bool,
}

/// What checking a hub's web artifact settings found, answering `check_web_artifacts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebArtifactsCheck {
    /// Whether a request to the public URL over HTTPS reached this hub's web listener.
    pub https: WebArtifactsProbe,
    /// Whether the hub could write, read back and delete a disposable object in storage.
    pub storage: WebArtifactsProbe,
}

/// One check's outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebArtifactsProbe {
    /// Whether it passed.
    pub ok: bool,
    /// What it found, in a sentence for the owner: on failure, what went wrong, without
    /// keys, signatures or response bodies from the service.
    pub message: String,
}

/// A published artifact, as owners manage it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PublishedArtifact {
    /// The artifact.
    pub artifact_id: ArtifactId,
    /// Its latest version's title; absent when its bytes cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its latest link.
    pub url: String,
    /// Its latest version.
    pub latest_version_id: ArtifactVersionId,
    /// Versions the hub keeps of it, at least 1.
    pub versions: u32,
    /// When its latest version was published.
    #[schemars(with = "crate::TimestampSchema")]
    pub updated_at: Timestamp,
}
