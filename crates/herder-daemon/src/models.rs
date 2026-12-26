//! The live model catalog: models.dev's database of models and prices, fetched at most once a
//! day and cached in the data directory, so pickers and the price table follow providers'
//! releases without a herder release. herder still curates the pickers: per provider, the
//! newest model of each line it names. Clients keep a bundled list for a host without one.
//!
//! models.dev is a third party, so what it says is checked before it is used: a model id
//! becomes a CLI argument, so only plain ids are kept, and names and prices must be sane.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use herder_adapters::price::{Price, Rates};
use herder_protocol::{Provider, ProviderModel};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::providers::Providers;

/// Where the catalog comes from.
pub const URL: &str = "https://models.dev/api.json";

/// How old the cached catalog may get before it is fetched again.
pub const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// How often the cache's age is checked, the first time this long after the daemon starts.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const FIRST_CHECK: Duration = Duration::from_secs(60);

const TIMEOUT: Duration = Duration::from_secs(30);

/// The most of models.dev herder reads; the whole database is about 7 MB.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Whether the catalog is fetched over HTTPS only; this crate's tests serve it over plain
/// HTTP on a local port.
const HTTPS_ONLY: bool = !cfg!(test);

/// The longest model name kept, in characters.
const MAX_NAME_CHARS: usize = 100;

/// A line of models a picker offers: its models.dev family, and a few words on it. While
/// models.dev lists none of the family, as for Mythos, which only verified organizations
/// get, the bundled catalog's model of the line is offered instead.
struct Line {
    family: &'static str,
    detail: Option<&'static str>,
}

const fn line(family: &'static str, detail: Option<&'static str>) -> Line {
    Line { family, detail }
}

/// What herder offers of each provider: the models.dev provider whose models its CLI takes,
/// the prefix its CLI wants on their ids, models the CLI takes by another name, and the lines,
/// in picker order. Cursor's models are not in models.dev, so clients keep its bundled list.
struct Curated {
    provider: Provider,
    source: &'static str,
    prefix: &'static str,
    aliases: &'static [(&'static str, &'static str, Option<&'static str>)],
    lines: &'static [Line],
}

const CURATED: &[Curated] = &[
    Curated {
        provider: Provider::Claude,
        source: "anthropic",
        prefix: "",
        // The Claude CLI's alias for its newest Opus, which new sessions start on.
        aliases: &[("opus", "Claude Opus (latest)", Some("Most capable"))],
        lines: &[
            line("claude-opus", None),
            line("claude-sonnet", Some("Fast, for everyday work")),
            line("claude-fable", None),
            line("claude-mythos", Some("Verified organizations only")),
            line("claude-haiku", Some("Fastest")),
        ],
    },
    Curated {
        provider: Provider::Codex,
        source: "openai",
        prefix: "",
        aliases: &[],
        lines: &[
            line("gpt-sol", Some("Most capable")),
            line("gpt-luna", None),
        ],
    },
    Curated {
        provider: Provider::Grok,
        source: "xai",
        prefix: "",
        aliases: &[],
        lines: &[line("grok", None)],
    },
    Curated {
        provider: Provider::Opencode,
        source: "opencode",
        prefix: "opencode/",
        aliases: &[],
        lines: &[
            line("claude-opus", None),
            line("claude-sonnet", None),
            line("gpt-sol", None),
            line("grok", None),
            line("kimi", None),
            line("glm", None),
        ],
    },
];

/// The models.dev providers whose prices herder keeps, the first naming a model winning.
const PRICED: [&str; 4] = ["anthropic", "openai", "xai", "opencode"];

/// The parts of models.dev herder uses, by its provider id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog(BTreeMap<String, Source>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Source {
    models: BTreeMap<String, Model>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Model {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    release_date: Option<String>,
    /// `deprecated`, `beta`, `alpha`, or absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(
        default,
        deserialize_with = "readable",
        skip_serializing_if = "Option::is_none"
    )]
    cost: Option<Cost>,
}

/// A cost, or `None` for one herder cannot read: that drops the price, not the model.
fn readable<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Cost>, D::Error> {
    let cost = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(cost).ok())
}

/// US dollars per million tokens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Cost {
    #[serde(flatten)]
    rates: CostRates,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tiers: Vec<CostTier>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CostRates {
    input: f64,
    output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache_write: Option<f64>,
}

/// The rates for a prompt over `tier.size` tokens, when `tier.kind` is `context`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CostTier {
    #[serde(flatten)]
    rates: CostRates,
    tier: TierKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TierKind {
    #[serde(rename = "type")]
    kind: String,
    size: u64,
}

impl CostRates {
    /// The rates. A missing cache rate is plain input: models.dev names no discount for
    /// reads, or no charge of its own for writes, as on OpenAI's older models.
    fn rates(&self) -> Rates {
        Rates {
            input: self.input,
            output: self.output,
            cache_read: self.cache_read.unwrap_or(self.input),
            cache_write: self.cache_write.unwrap_or(self.input),
        }
    }

    /// Whether every rate is a price: finite and not negative.
    fn valid(&self) -> bool {
        [
            Some(self.input),
            Some(self.output),
            self.cache_read,
            self.cache_write,
        ]
        .into_iter()
        .flatten()
        .all(|rate| rate.is_finite() && rate >= 0.0)
    }
}

impl Cost {
    fn valid(&self) -> bool {
        self.rates.valid() && self.tiers.iter().all(|tier| tier.rates.valid())
    }
}

impl Model {
    /// `model` as read from models.dev, if herder may use it: its cost is dropped when it is
    /// not a price, and the model when its id or name is not one.
    fn checked(mut self) -> Option<Self> {
        self.cost = self.cost.filter(Cost::valid);
        (valid_id(&self.id) && valid_name(&self.name)).then_some(self)
    }
}

/// Whether `id` is a plain model id, safe as a CLI's `--model` argument: letters, digits and
/// `._:/[]-`, starting with a letter or digit, at most 128 characters.
fn valid_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    id.len() <= 128
        && bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"._:/[]-".contains(&b))
}

/// Whether `name` can be shown as a model's name: not empty, short, and printable: no control
/// or format character (such as a bidi override or a zero-width space), no line or paragraph
/// separator, and no private-use or unassigned character.
fn valid_name(name: &str) -> bool {
    use unicode_general_category::{GeneralCategory, get_general_category};
    !name.trim().is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(|c| {
            matches!(
                get_general_category(c),
                GeneralCategory::Control
                    | GeneralCategory::Format
                    | GeneralCategory::LineSeparator
                    | GeneralCategory::ParagraphSeparator
                    | GeneralCategory::PrivateUse
                    | GeneralCategory::Unassigned
            )
        })
}

/// models.dev's providers herder reads, each as its models; the others are skipped unread.
struct Wanted(BTreeMap<String, serde_json::Value>);

impl<'de> Deserialize<'de> for Wanted {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Any {
            #[serde(default)]
            models: serde_json::Value,
        }
        struct Providers;
        impl<'de> Visitor<'de> for Providers {
            type Value = Wanted;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("models.dev's providers")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Wanted, A::Error> {
                let mut kept = BTreeMap::new();
                while let Some(id) = map.next_key::<String>()? {
                    if PRICED.contains(&id.as_str()) {
                        kept.insert(id, map.next_value::<Any>()?.models);
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(Wanted(kept))
            }
        }
        deserializer.deserialize_map(Providers)
    }
}

impl Catalog {
    /// models.dev's `api.json`, keeping only the providers herder offers or prices.
    pub fn parse(json: &str) -> Result<Self, String> {
        let Wanted(all) =
            serde_json::from_str(json).map_err(|err| format!("not models.dev's JSON: {err}"))?;
        let mut kept = BTreeMap::new();
        for (id, models) in all {
            // A model herder cannot read or use is skipped, not the whole catalog.
            let models = match models {
                serde_json::Value::Object(models) => models
                    .into_iter()
                    .filter_map(|(key, model)| {
                        let model = serde_json::from_value::<Model>(model).ok()?.checked()?;
                        Some((key, model))
                    })
                    .collect(),
                _ => BTreeMap::new(),
            };
            kept.insert(id, Source { models });
        }
        Ok(Self(kept))
    }

    /// The models each provider's pickers offer: its aliases, then the newest model of each
    /// line, else the bundled catalog's. A provider the catalog has no line of is left out:
    /// its bundled list serves as well.
    pub fn offered(&self) -> HashMap<Provider, Vec<ProviderModel>> {
        let mut offered = HashMap::new();
        for curated in CURATED {
            let Some(source) = self.0.get(curated.source) else {
                continue;
            };
            if !curated
                .lines
                .iter()
                .any(|line| newest(source, line.family).is_some())
            {
                continue;
            }
            let aliases = curated
                .aliases
                .iter()
                .map(|(id, name, detail)| ProviderModel {
                    id: (*id).to_owned(),
                    name: (*name).to_owned(),
                    detail: detail.map(str::to_owned),
                });
            let lines = curated.lines.iter().filter_map(|line| {
                let (id, name) = match newest(source, line.family) {
                    Some(model) => (
                        format!("{}{}", curated.prefix, model.id),
                        model.name.clone(),
                    ),
                    None => bundled(&curated.provider, curated.prefix, line.family)?,
                };
                Some(ProviderModel {
                    id,
                    name,
                    detail: line.detail.map(str::to_owned),
                })
            });
            let models: Vec<ProviderModel> = aliases.chain(lines).collect();
            offered.insert(curated.provider.clone(), models);
        }
        offered
    }

    /// Every priced model's price, by its id.
    pub fn prices(&self) -> HashMap<String, Price> {
        let mut prices = HashMap::new();
        for source in PRICED.iter().filter_map(|id| self.0.get(*id)) {
            for model in source.models.values() {
                let Some(cost) = &model.cost else { continue };
                let tiers = cost
                    .tiers
                    .iter()
                    .filter(|tier| tier.tier.kind == "context")
                    .map(|tier| (tier.tier.size, tier.rates.rates()))
                    .collect();
                prices.entry(model.id.clone()).or_insert(Price {
                    rates: cost.rates.rates(),
                    tiers,
                });
            }
        }
        prices
    }
}

/// The bundled catalog's `(id, name)` for `provider`'s line of `family`: its first model whose
/// id, without `prefix`, has every part of the family's name, as `gpt-6.1-sol` has `gpt-sol`'s.
fn bundled(provider: &Provider, prefix: &str, family: &str) -> Option<(String, String)> {
    let entry = herder_client_core::catalog_entry(provider)?;
    let model = entry.models.iter().find(|model| {
        let id = model.id.strip_prefix(prefix).unwrap_or(model.id);
        let parts: Vec<&str> = id.split('-').collect();
        family.split('-').all(|part| parts.contains(&part))
    })?;
    Some((model.id.to_owned(), model.name.to_owned()))
}

/// The newest current model of `family` in `source`. A deprecated, beta or alpha model is skipped,
/// and so is a variant: a model whose id is another one's of the family plus a suffix, such as
/// `-healthcare` or a `-YYYYMMDD` snapshot, but not a version's next number (`claude-opus-5`
/// and `claude-opus-5-6`). Of models released the same day, the higher version wins.
fn newest<'a>(source: &'a Source, family: &str) -> Option<&'a Model> {
    let family: Vec<&Model> = source
        .models
        .values()
        .filter(|model| model.family.as_deref() == Some(family))
        .collect();
    family
        .iter()
        .filter(|model| {
            !matches!(
                model.status.as_deref(),
                Some("deprecated" | "beta" | "alpha")
            )
        })
        // Compared with the skipped ones too: a variant outlives its deprecated model.
        .filter(|model| {
            !family.iter().any(|other| {
                model
                    .id
                    .strip_prefix(other.id.as_str())
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|suffix| {
                        !suffix.bytes().all(|b| b.is_ascii_digit()) || suffix.len() == 8
                    })
            })
        })
        .max_by_key(|model| (&model.release_date, version(&model.id), &model.id))
        .copied()
}

/// The numbers in `id`, in order, so `claude-opus-5-1` ([5, 1]) is above `claude-opus-5` ([5])
/// and `gpt-6.2` above `gpt-6`.
fn version(id: &str) -> Vec<u64> {
    id.split(|c: char| !c.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
        .collect()
}

/// The cached catalog at `path`; `None` when there is none or it cannot be read.
/// It is checked as a fetched one is: an older or looser herder may have written it.
pub fn load(path: &Path) -> Option<Catalog> {
    let text = std::fs::read_to_string(path).ok()?;
    let Catalog(sources) = serde_json::from_str(&text)
        .map_err(|err| debug!("ignoring the model catalog {}: {err}", path.display()))
        .ok()?;
    let checked = sources
        .into_iter()
        .map(|(id, source)| {
            let models = source
                .models
                .into_iter()
                .filter_map(|(key, model)| Some((key, model.checked()?)))
                .collect();
            (id, Source { models })
        })
        .collect();
    Some(Catalog(checked))
}

/// Whether the catalog cached at `path` is missing, older than [`MAX_AGE`], or cannot be
/// read, as a truncated file or one an older herder wrote.
fn stale(path: &Path) -> bool {
    let old = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .is_none_or(|age| age > MAX_AGE);
    old || load(path).is_none()
}

/// Fetches the catalog from `url` and caches it at `path`, whole or not at all. One without a
/// model to offer or a price is refused, so that it does not replace a good one. Blocks on the
/// network.
pub fn fetch(url: &str, path: &Path) -> Result<Catalog, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .https_only(HTTPS_ONLY)
        .build()
        .into();
    let mut body = String::new();
    agent
        .get(url)
        .call()
        .map_err(|err| format!("cannot reach {url}: {err}"))?
        .body_mut()
        .as_reader()
        .take(MAX_BYTES)
        .read_to_string(&mut body)
        .map_err(|err| format!("cannot read {url}: {err}"))?;
    let catalog = Catalog::parse(&body)?;
    if catalog.offered().is_empty() || catalog.prices().is_empty() {
        return Err(format!("{url} lists no model herder can use"));
    }
    let json = serde_json::to_string(&catalog).map_err(|err| err.to_string())?;
    let cannot = |err: std::io::Error| format!("cannot cache {}: {err}", path.display());
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, json).map_err(cannot)?;
    std::fs::rename(&partial, path).map_err(cannot)?;
    Ok(catalog)
}

/// Offers `catalog`'s models through `providers` and prices with it.
pub fn apply(catalog: &Catalog, providers: &Providers) {
    herder_adapters::price::set_live(catalog.prices());
    providers.set_models(catalog.offered());
}

/// Uses the catalog cached at `path` at once, then [`refresh`]es it from [`URL`] every
/// [`CHECK_INTERVAL`], until `shutdown`.
pub async fn run(
    path: PathBuf,
    providers: Providers,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if let Some(catalog) = load(&path) {
        apply(&catalog, &providers);
    }
    let start = tokio::time::Instant::now() + FIRST_CHECK;
    let mut every = tokio::time::interval_at(start, CHECK_INTERVAL);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = every.tick() => refresh(URL, &path, &providers).await,
        }
    }
}

/// Fetches the catalog from `url` into `path` and uses it, when the cached one is [`stale`]
/// and this host has a provider CLI to offer models for. A failed fetch keeps the last
/// catalog.
async fn refresh(url: &str, path: &Path, providers: &Providers) {
    if !providers.snapshot().iter().any(|status| status.installed) || !stale(path) {
        return;
    }
    let fetched = {
        let (url, path) = (url.to_owned(), path.to_owned());
        tokio::task::spawn_blocking(move || fetch(&url, &path)).await
    };
    match fetched {
        Ok(Ok(catalog)) => apply(&catalog, providers),
        Ok(Err(err)) => debug!("cannot fetch the model catalog: {err}"),
        Err(err) => debug!("the model catalog fetch failed: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    /// models.dev's providers herder reads, recorded on 2026-12-22 and trimmed to the fields it
    /// reads, with OpenCode's models cut to the lines herder offers and one provider it skips.
    const RECORDED: &str = include_str!("../fixtures/models.dev.json");

    fn catalog() -> Catalog {
        Catalog::parse(RECORDED).unwrap()
    }

    fn ids(models: &[ProviderModel]) -> Vec<&str> {
        models.iter().map(|model| model.id.as_str()).collect()
    }

    #[test]
    fn pickers_offer_the_newest_current_model_of_each_line() {
        let offered = catalog().offered();
        assert_eq!(
            ids(&offered[&Provider::Claude]),
            [
                "opus",
                "claude-opus-5-6",
                "claude-sonnet-5-6",
                "claude-fable-5-2",
                "claude-mythos-5-2",
                "claude-haiku-5-5"
            ]
        );
        // models.dev lists no Mythos, which verified organizations still get: the bundled
        // catalog's stands in.
        let mythos = &offered[&Provider::Claude][4];
        assert_eq!(mythos.name, "Claude Mythos 5.2");
        assert_eq!(
            mythos.detail.as_deref(),
            Some("Verified organizations only")
        );
        assert_eq!(offered[&Provider::Claude][0].name, "Claude Opus (latest)");
        assert_eq!(offered[&Provider::Claude][2].name, "Claude Sonnet 5.6");
        // `gpt-6.2-sol-healthcare` is newer, but a variant of `gpt-6.2-sol`.
        assert_eq!(
            ids(&offered[&Provider::Codex]),
            ["gpt-6.2-sol", "gpt-6-luna"]
        );
        // `grok-4.20-…` sorts above `grok-4.7` by number, but was released before it.
        assert_eq!(ids(&offered[&Provider::Grok]), ["grok-4.7"]);
        // OpenCode's ids carry its prefix; its deprecated `grok-code` is gone.
        assert_eq!(
            ids(&offered[&Provider::Opencode]),
            [
                "opencode/claude-opus-5-6",
                "opencode/claude-sonnet-5-6",
                "opencode/gpt-6.2-sol",
                "opencode/grok-4.7",
                "opencode/kimi-k3",
                "opencode/glm-5.3"
            ]
        );
        assert!(!offered.contains_key(&Provider::Cursor));
    }

    #[test]
    fn a_variant_of_a_deprecated_model_is_not_offered() {
        let model = |id: &str, released: &str, status: &str| {
            format!(
                r#""{id}": {{"id": "{id}", "name": "{id}", "family": "gpt-sol",
                    "release_date": "{released}"{status}}}"#
            )
        };
        let source: Source = serde_json::from_str(&format!(
            r#"{{"models": {{{}, {}, {}}}}}"#,
            model("gpt-6.1-sol", "2026-09-01", r#", "status": "deprecated""#),
            model("gpt-6.1-sol-healthcare", "2026-11-24", ""),
            model("gpt-6.2-sol", "2026-11-17", ""),
        ))
        .unwrap();
        assert_eq!(newest(&source, "gpt-sol").unwrap().id, "gpt-6.2-sol");
    }

    #[test]
    fn prices_carry_cache_rates_and_long_context_tiers() {
        let prices = catalog().prices();
        let sonnet = &prices["claude-sonnet-5-5"];
        assert_eq!(sonnet.rates.cache_read, 0.1);
        assert_eq!(sonnet.rates.cache_write, 2.5);
        assert!(sonnet.tiers.is_empty());
        let haiku = &prices["claude-haiku-5-5"];
        assert_eq!(haiku.rates.input, 0.1);
        assert_eq!(haiku.tiers.len(), 1);
        let (size, long) = haiku.tiers[0];
        assert_eq!(size, 100_000);
        assert_eq!((long.input, long.output, long.cache_read), (0.5, 2.5, 0.05));
        // No cache-write rate of its own: written tokens cost what other input does.
        let mini = &prices["gpt-5.4-mini"];
        assert_eq!(mini.rates.cache_write, mini.rates.input);
        // A provider herder does not price is not read.
        assert!(!prices.contains_key("x"));
    }

    #[test]
    fn a_line_models_dev_lacks_offers_the_bundled_model() {
        let json = r#"{"anthropic": {"models": {
            "claude-opus-9": {"id": "claude-opus-9", "name": "Claude Opus 9",
                "family": "claude-opus", "release_date": "2027-01-01"},
            "claude-mythos-6": {"id": "claude-mythos-6", "name": "Claude Mythos 6",
                "family": "claude-mythos", "release_date": "2027-01-01"},
            "broken": {"id": 7}
        }}}"#;
        let offered = Catalog::parse(json).unwrap().offered();
        assert_eq!(
            ids(&offered[&Provider::Claude]),
            [
                "opus",
                "claude-opus-9",
                "claude-sonnet-5-6",
                "claude-fable-5-2",
                "claude-mythos-6",
                "claude-haiku-5-5"
            ]
        );
        assert!(Catalog::parse("not json").is_err());
        // Bundled models alone are no catalog: the clients' bundled list serves.
        let empty = Catalog::parse(r#"{"anthropic": {"models": {}}}"#).unwrap();
        assert!(empty.offered().is_empty());
    }

    #[test]
    fn ids_names_and_prices_that_are_not_plain_are_dropped() {
        // `id` and `name` as JSON writes them.
        let model = |id: &str, name: &str, input: &str| {
            format!(
                r#""{id}": {{"id": "{id}", "name": "{name}", "family": "claude-opus",
                    "release_date": "2027-01-01", "cost": {{"input": {input}, "output": 1}}}}"#
            )
        };
        let json = format!(
            r#"{{"anthropic": {{"models": {{{}, {}, {}, {}, {}}}}}}}"#,
            model("--dangerously-skip-permissions", "Flag", "1"),
            model(r"claude-opus-9\u001b[31m", "Escape", "1"),
            model("claude-opus-10", &"Long ".repeat(30), "1"),
            model("claude-opus-11", "Claude Opus 11", "-1"),
            model("claude-opus-12[1m]", "Claude Opus 12", "1"),
        );
        let catalog = Catalog::parse(&json).unwrap();
        // The models with a bad id or name are gone; a bad price drops only the price.
        let mut kept: Vec<&str> = catalog.0["anthropic"]
            .models
            .keys()
            .map(String::as_str)
            .collect();
        kept.sort_unstable();
        assert_eq!(kept, ["claude-opus-11", "claude-opus-12[1m]"]);
        let prices = catalog.prices();
        assert_eq!(prices.keys().collect::<Vec<_>>(), ["claude-opus-12[1m]"]);
    }

    #[test]
    fn a_name_with_an_invisible_or_reordering_character_is_dropped() {
        for hidden in [
            '\u{202E}',
            '\u{2066}',
            '\u{200B}',
            '\u{2028}',
            '\u{2029}',
            '\u{7}',
            '\u{E000}',
            '\u{10FFFF}',
        ] {
            assert!(!valid_name(&format!("Claude{hidden} Opus")), "{:?}", hidden);
        }
        assert!(valid_name("Claude Opus 9 – préversion"));
    }

    #[test]
    fn a_cached_model_is_checked_as_a_fetched_one_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        // As an older herder, which checked nothing, could have cached it.
        let cached = r#"{"anthropic": {"models": {
            "claude-opus-9": {"id": "claude-opus-9", "name": "Claude Opus 9",
                "family": "claude-opus", "release_date": "2027-01-01",
                "cost": {"input": -1, "output": 1}},
            "--evil": {"id": "--evil", "name": "Evil", "family": "claude-opus",
                "release_date": "2099-01-01", "cost": {"input": -5, "output": 1}}
        }}}"#;
        std::fs::write(&path, cached).unwrap();
        let catalog = load(&path).unwrap();
        // The bad id is not offered; the good one is, without its bad price.
        assert_eq!(catalog.offered()[&Provider::Claude][1].id, "claude-opus-9");
        assert!(catalog.prices().is_empty());
    }

    #[test]
    fn a_cost_that_cannot_be_read_drops_the_price_and_keeps_the_model() {
        for cost in [
            r#""free""#,
            r#"{"input": 1}"#,
            r#"{"input": 1, "output": 2, "tiers": [{"input": 1, "output": 2}]}"#,
        ] {
            let json = format!(
                r#"{{"anthropic": {{"models": {{"claude-opus-9": {{"id": "claude-opus-9",
                    "name": "Claude Opus 9", "family": "claude-opus",
                    "release_date": "2027-01-01", "cost": {cost}}}}}}}}}"#
            );
            let catalog = Catalog::parse(&json).unwrap();
            assert_eq!(
                catalog.offered()[&Provider::Claude][1].id,
                "claude-opus-9",
                "{cost}"
            );
            assert!(catalog.prices().is_empty(), "{cost}");
        }
    }

    #[test]
    fn an_answer_with_no_usable_model_leaves_the_cached_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        fetch(&serve(RECORDED), &path).unwrap();
        for empty in [
            "{}",
            r#"{"error": "down"}"#,
            r#"{"anthropic": {"models": {}}}"#,
        ] {
            assert!(fetch(&serve(empty), &path).is_err(), "{empty}");
            assert_eq!(load(&path), Some(catalog()), "{empty}");
        }
    }

    #[test]
    fn beta_models_are_skipped_and_a_same_day_higher_version_wins() {
        let json = r#"{"anthropic": {"models": {
            "claude-opus-5": {"id": "claude-opus-5", "name": "Claude Opus 5",
                "family": "claude-opus", "release_date": "2027-01-01"},
            "claude-opus-5-1": {"id": "claude-opus-5-1", "name": "Claude Opus 5.1",
                "family": "claude-opus", "release_date": "2027-01-01"},
            "claude-opus-6": {"id": "claude-opus-6", "name": "Claude Opus 6",
                "family": "claude-opus", "release_date": "2027-02-01", "status": "beta"},
            "claude-opus-7": {"id": "claude-opus-7", "name": "Claude Opus 7",
                "family": "claude-opus", "release_date": "2027-03-01", "status": "alpha"}
        }}}"#;
        let offered = Catalog::parse(json).unwrap().offered();
        assert_eq!(offered[&Provider::Claude][1].id, "claude-opus-5-1");
    }

    /// Serves `body` once over HTTP on a local port, as models.dev would.
    fn serve(body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api.json", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = std::io::Read::read(&mut stream, &mut request);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        url
    }

    #[test]
    fn a_fetched_catalog_is_cached_and_fresh_until_a_day_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        assert!(load(&path).is_none());
        assert!(stale(&path));
        let fetched = fetch(&serve(RECORDED), &path).unwrap();
        assert_eq!(fetched, catalog());
        assert_eq!(load(&path), Some(fetched));
        assert!(!stale(&path));
        // Written whole: nothing is left beside it.
        let files = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(files, 1);
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(stale(&path));
    }

    /// Providers with a fake Claude CLI that answers `--version` when `installed`, and every
    /// other provider's CLI missing, whatever this machine has on `PATH`.
    fn providers(dir: &Path, installed: bool) -> Providers {
        let claude = if installed {
            crate::providers::tests::script(dir, "claude", "#!/bin/sh\necho 2.1.0\n")
        } else {
            dir.join("claude")
        };
        let mut binaries: HashMap<Provider, PathBuf> = crate::accounts::PROVIDERS
            .iter()
            .map(|provider| (provider.clone(), dir.join(provider.as_str())))
            .collect();
        binaries.insert(Provider::Claude, claude);
        Providers::new(binaries, crate::accounts::Clis::new())
    }

    fn claude_models(providers: &Providers) -> Vec<ProviderModel> {
        providers
            .snapshot()
            .into_iter()
            .find(|status| status.provider == Provider::Claude)
            .unwrap()
            .models
    }

    /// A catalog of one made-up model, so a test that applies it prices no real model.
    const TINY: &str = r#"{"anthropic": {"models": {"claude-opus-99": {"id": "claude-opus-99",
        "name": "Claude Opus 99", "family": "claude-opus", "release_date": "2099-01-01",
        "cost": {"input": 1, "output": 2}}}}}"#;

    #[tokio::test]
    async fn a_host_with_a_provider_cli_fetches_the_catalog_and_offers_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        let providers = providers(dir.path(), true);
        refresh(&serve(TINY), &path, &providers).await;
        assert!(path.exists());
        assert_eq!(
            ids(&claude_models(&providers)[..2]),
            ["opus", "claude-opus-99"]
        );
    }

    #[tokio::test]
    async fn a_host_without_a_provider_cli_fetches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        let providers = providers(dir.path(), false);
        refresh(&serve(TINY), &path, &providers).await;
        assert!(!path.exists());
        assert!(claude_models(&providers).is_empty());
    }

    #[tokio::test]
    async fn a_cache_that_cannot_be_read_is_fetched_again_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        std::fs::write(&path, r#"{"anthropic": {"mod"#).unwrap();
        let providers = providers(dir.path(), true);
        refresh(&serve(TINY), &path, &providers).await;
        assert!(load(&path).is_some());
        assert_eq!(claude_models(&providers)[1].id, "claude-opus-99");
    }

    #[tokio::test]
    async fn the_daemon_offers_its_cached_catalog_as_it_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");
        std::fs::write(
            &path,
            serde_json::to_string(&Catalog::parse(TINY).unwrap()).unwrap(),
        )
        .unwrap();
        // No CLI, so nothing is fetched: what is offered comes from the cache.
        let providers = providers(dir.path(), false);
        let shutdown = tokio_util::sync::CancellationToken::new();
        let running = tokio::spawn(run(path, providers.clone(), shutdown.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while claude_models(&providers).is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(claude_models(&providers)[1].id, "claude-opus-99");
        shutdown.cancel();
        running.await.unwrap();
    }
}
