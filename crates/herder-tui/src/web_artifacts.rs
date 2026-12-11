//! The web artifacts screen, from the fleet: how a hub's owners turn artifact links on, set
//! where its web listener binds, its public URL, retention and storage, check HTTPS and
//! storage, and unpublish artifacts. Its state, keys and reducer.
//!
//! `l` on a hub in the fleet opens it, for its owners. `e` turns links on or off, `l` sets
//! the listener, `u` the public URL, `t` the retention and `s` the storage; each applies at
//! once. `c` checks the settings, `d` unpublishes the selected artifact once `y` confirms,
//! and `r` asks again. Settings the hub's config file manages show here but do not change.
//! Bucket keys stay in the hub's environment: the screen says only whether they are there.

use herder_protocol::{
    ArtifactId, CommandBody, CommandResult, HostId, PublishedArtifact, Role, WebArtifactSettings,
    WebArtifactStorage, WebArtifacts as Web, WebArtifactsCheck,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::Action;
use crate::app::{App, Effect};
use crate::backup::Known;
use crate::compose::Origin;
use crate::secrets::Load;

/// The web artifacts screen, over the fleet.
#[derive(Clone, Debug, PartialEq)]
pub struct WebArtifacts {
    /// The hub.
    pub hub: HostId,
    /// Its settings, and where they come from.
    pub web: Load<Web>,
    /// The artifacts it publishes; asked for while links are on.
    pub published: Load<Vec<PublishedArtifact>>,
    /// What the last check found.
    pub check: Option<Load<WebArtifactsCheck>>,
    /// The artifact selected, by its index in `published`.
    pub at: usize,
    /// A value being typed.
    pub prompt: Option<Prompt>,
    /// The artifact to unpublish, once confirmed.
    pub unpublishing: Option<PublishedArtifact>,
    /// A change on its way to the hub, so the screen says so.
    pub sending: bool,
}

/// A value the screen asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub field: Field,
    /// What was typed.
    pub text: String,
}

/// What a [`Prompt`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    /// The web listener's `ip:port`.
    Listen,
    /// The public HTTPS origin.
    PublicUrl,
    /// Days versions are kept; empty keeps them forever.
    Retention,
    /// The bucket; empty keeps files on the hub's disk.
    Bucket,
    /// The bucket's service endpoint, for the bucket typed before; empty is AWS.
    Endpoint { bucket: String },
    /// The bucket's region, for the bucket and endpoint typed before.
    Region {
        bucket: String,
        endpoint: Option<String>,
    },
}

impl Field {
    /// What the prompt says it asks for.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Listen => "web listener (ip:port your HTTPS proxy, tunnel or ingress reaches)",
            Self::PublicUrl => "public URL (https://artifacts.example.com)",
            Self::Retention => "days versions are kept (empty keeps them forever)",
            Self::Bucket => "S3-compatible bucket (empty keeps files on the hub's disk)",
            Self::Endpoint { .. } => "bucket endpoint, such as R2's (empty for AWS)",
            Self::Region { .. } => "bucket region (auto for R2, empty for the default)",
        }
    }
}

/// A command of the screen to a hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// `get_web_artifacts`.
    Get(HostId),
    /// `set_web_artifacts`, answered with what the hub applied.
    Set(HostId),
    /// `check_web_artifacts`.
    Check(HostId),
    /// `list_published_artifacts`.
    List(HostId),
    /// `unpublish_artifact`.
    Unpublish(HostId, ArtifactId),
}

/// Input to the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Close the prompt or confirmation, or the screen.
    Close,
    /// Select the previous artifact.
    Up,
    /// Select the next artifact.
    Down,
    /// Ask the hub again.
    Reload,
    /// Turn links on or off.
    Enable,
    /// Set the web listener.
    Listen,
    /// Set the public URL.
    PublicUrl,
    /// Set the retention.
    Retention,
    /// Set the storage.
    Storage,
    /// Check the settings.
    Check,
    /// Unpublish the selected artifact, once confirmed.
    Unpublish,
    /// Confirm unpublishing.
    Yes,
    /// Type a character.
    Char(char),
    /// Delete the last character.
    Backspace,
    /// Clear the prompt.
    Clear,
    /// Go on with what was typed.
    Submit,
}

/// The action a key asks for on the screen.
pub fn for_key(key: KeyEvent, screen: &WebArtifacts) -> Option<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let input = if screen.prompt.is_some() {
        match key.code {
            KeyCode::Esc => Input::Close,
            KeyCode::Enter => Input::Submit,
            KeyCode::Backspace => Input::Backspace,
            KeyCode::Char('u') if ctrl => Input::Clear,
            KeyCode::Char(c) if !ctrl => Input::Char(c),
            _ => return None,
        }
    } else if screen.unpublishing.is_some() {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => Input::Yes,
            KeyCode::Char('n') | KeyCode::Esc | KeyCode::Backspace => Input::Close,
            _ => return None,
        }
    } else {
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => Input::Close,
            KeyCode::Char('k') | KeyCode::Up => Input::Up,
            KeyCode::Char('j') | KeyCode::Down => Input::Down,
            KeyCode::Char('r') => Input::Reload,
            KeyCode::Char('e') => Input::Enable,
            KeyCode::Char('l') => Input::Listen,
            KeyCode::Char('u') => Input::PublicUrl,
            KeyCode::Char('t') => Input::Retention,
            KeyCode::Char('s') => Input::Storage,
            KeyCode::Char('c') => Input::Check,
            KeyCode::Char('d') => Input::Unpublish,
            KeyCode::Char('?') => return Some(Action::ToggleHelp),
            _ => return None,
        }
    };
    Some(Action::WebArtifacts(input))
}

impl WebArtifacts {
    /// The settings the hub has, once it said.
    fn settings(&self) -> Option<&WebArtifactSettings> {
        match &self.web {
            Load::Loaded(web) => Some(&web.settings),
            _ => None,
        }
    }

    /// Whether the hub's config file manages the settings.
    pub fn deployment(&self) -> bool {
        matches!(&self.web, Load::Loaded(web) if web.deployment)
    }
}

fn send(hub: &HostId, command: CommandBody, sent: Sent) -> Effect {
    Effect::Send {
        host_id: hub.clone(),
        command,
        origin: Origin::WebArtifacts(sent),
    }
}

/// `get_web_artifacts` to `hub`.
fn ask(hub: &HostId) -> Effect {
    send(hub, CommandBody::GetWebArtifacts, Sent::Get(hub.clone()))
}

/// `list_published_artifacts` to `hub`.
fn list(hub: &HostId) -> Effect {
    send(
        hub,
        CommandBody::ListPublishedArtifacts,
        Sent::List(hub.clone()),
    )
}

/// `set_web_artifacts` of `settings` to `hub`.
fn set(hub: &HostId, settings: WebArtifactSettings) -> Effect {
    send(
        hub,
        CommandBody::SetWebArtifacts {
            settings: Box::new(settings),
        },
        Sent::Set(hub.clone()),
    )
}

/// `text` trimmed, or `None` when that leaves nothing.
fn given(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

impl App {
    /// Opens the web artifacts screen for the fleet's selected machine, when it is a hub
    /// this client owns and reaches.
    pub(crate) fn open_web_artifacts(&mut self) -> Vec<Effect> {
        let Some(panel) = &self.machine_panel else {
            return Vec::new();
        };
        let Some(at) = panel.selected(&self.machines) else {
            return Vec::new();
        };
        let machine = &self.machines[at];
        let refusal = if machine.role.is_some_and(|role| role != Role::Owner) {
            Some("web artifacts: only the hub's owners set them up".to_owned())
        } else if machine.connection != herder_client_core::ConnectionState::Connected {
            Some("web artifacts: the machine is not connected".to_owned())
        } else if panel.links.get(&machine.host_id) != Some(&Known::Hub) {
            Some(format!(
                "web artifacts: {} is not a hub; artifact links are served by the hub, so \
                 select it and press l",
                machine.name
            ))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.notice = Some(refusal);
            return Vec::new();
        }
        let hub = machine.host_id.clone();
        let effects = vec![ask(&hub)];
        if let Some(panel) = &mut self.machine_panel {
            panel.web = Some(WebArtifacts {
                hub,
                web: Load::Asking,
                published: Load::Asking,
                check: None,
                at: 0,
                prompt: None,
                unpublishing: None,
                sending: false,
            });
        }
        effects
    }

    /// Carries out one input to the web artifacts screen.
    pub(crate) fn web_artifacts_input(&mut self, input: Input) -> Vec<Effect> {
        let Some(panel) = &mut self.machine_panel else {
            return Vec::new();
        };
        let Some(screen) = &mut panel.web else {
            return Vec::new();
        };
        if let Some(prompt) = &mut screen.prompt {
            match input {
                Input::Close => screen.prompt = None,
                Input::Char(c) => prompt.text.push(c),
                Input::Backspace => {
                    prompt.text.pop();
                }
                Input::Clear => prompt.text.clear(),
                Input::Submit => {
                    if let Some(prompt) = screen.prompt.take() {
                        return submit(screen, prompt, &mut self.notice);
                    }
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Some(artifact) = &screen.unpublishing {
            let artifact = artifact.artifact_id.clone();
            screen.unpublishing = None;
            if input == Input::Yes {
                screen.sending = true;
                return vec![send(
                    &screen.hub,
                    CommandBody::UnpublishArtifact {
                        artifact_id: artifact.clone(),
                    },
                    Sent::Unpublish(screen.hub.clone(), artifact),
                )];
            }
            return Vec::new();
        }
        let hub = screen.hub.clone();
        let count = match &screen.published {
            Load::Loaded(published) => published.len(),
            _ => 0,
        };
        // A change needs the hub's settings, which its config file may manage.
        let editable = |screen: &WebArtifacts| -> Result<WebArtifactSettings, String> {
            match &screen.web {
                Load::Loaded(web) if web.deployment => Err(
                    "web artifacts: the hub's config file manages these settings; remove its \
                     [hub.web] section and restart the hub to set them here"
                        .to_owned(),
                ),
                Load::Loaded(web) => Ok(web.settings.clone()),
                _ => Err("web artifacts: the hub has not said how they are set yet".to_owned()),
            }
        };
        let ask_for = |screen: &mut WebArtifacts, field: Field, text: String| {
            screen.prompt = Some(Prompt { field, text });
        };
        match input {
            Input::Close => panel.web = None,
            Input::Up => screen.at = screen.at.saturating_sub(1),
            Input::Down => screen.at = (screen.at + 1).min(count.saturating_sub(1)),
            Input::Reload => {
                screen.web = Load::Asking;
                return vec![ask(&hub)];
            }
            Input::Enable => match editable(screen) {
                Ok(mut settings) => {
                    settings.enabled = !settings.enabled;
                    screen.sending = true;
                    return vec![set(&hub, settings)];
                }
                Err(why) => self.notice = Some(why),
            },
            Input::Listen | Input::PublicUrl | Input::Retention | Input::Storage => {
                match editable(screen) {
                    Ok(settings) => {
                        let (field, text) = match input {
                            Input::Listen => (Field::Listen, settings.listen.unwrap_or_default()),
                            Input::PublicUrl => {
                                (Field::PublicUrl, settings.public_url.unwrap_or_default())
                            }
                            Input::Retention => (
                                Field::Retention,
                                settings
                                    .retention_days
                                    .map(|days| days.to_string())
                                    .unwrap_or_default(),
                            ),
                            _ => (
                                Field::Bucket,
                                match settings.storage {
                                    WebArtifactStorage::S3 { bucket, .. } => bucket,
                                    WebArtifactStorage::Disk => String::new(),
                                },
                            ),
                        };
                        ask_for(screen, field, text);
                    }
                    Err(why) => self.notice = Some(why),
                }
            }
            Input::Check => match screen.settings() {
                Some(settings) => {
                    let settings = settings.clone();
                    screen.check = Some(Load::Asking);
                    return vec![send(
                        &hub,
                        CommandBody::CheckWebArtifacts {
                            settings: Box::new(settings),
                        },
                        Sent::Check(hub.clone()),
                    )];
                }
                None => {
                    self.notice =
                        Some("web artifacts: the hub has not said how they are set yet".to_owned());
                }
            },
            Input::Unpublish => match &screen.published {
                Load::Loaded(published) if !published.is_empty() => {
                    screen.unpublishing = published.get(screen.at).cloned();
                }
                _ => self.notice = Some("web artifacts: nothing published to unpublish".to_owned()),
            },
            Input::Yes | Input::Char(_) | Input::Backspace | Input::Clear | Input::Submit => {}
        }
        Vec::new()
    }

    /// Takes the hub's answer to a command of the screen.
    pub(crate) fn web_artifacts_sent(
        &mut self,
        sent: Sent,
        result: Result<CommandResult, String>,
    ) -> Vec<Effect> {
        let Some(screen) = self
            .machine_panel
            .as_mut()
            .and_then(|panel| panel.web.as_mut())
        else {
            return Vec::new();
        };
        let ours = |hub: &HostId| *hub == screen.hub;
        match sent {
            Sent::Get(hub) | Sent::Set(hub) if ours(&hub) => {
                screen.sending = false;
                match result {
                    Ok(CommandResult::WebArtifacts { web_artifacts }) => {
                        let on = web_artifacts.settings.enabled;
                        screen.web = Load::Loaded(*web_artifacts);
                        if on {
                            screen.published = Load::Asking;
                            return vec![list(&hub)];
                        }
                        screen.published = Load::Loaded(Vec::new());
                    }
                    Ok(other) => screen.web = Load::Failed(format!("unexpected answer {other:?}")),
                    // A refused change leaves the settings as the hub has them.
                    Err(why) if matches!(screen.web, Load::Loaded(_)) => {
                        self.notice = Some(format!("web artifacts: {why}"));
                    }
                    Err(why) => screen.web = Load::Failed(why),
                }
            }
            Sent::Check(hub) if ours(&hub) => {
                screen.check = Some(match result {
                    Ok(CommandResult::WebArtifactsCheck { check }) => Load::Loaded(check),
                    Ok(other) => Load::Failed(format!("unexpected answer {other:?}")),
                    Err(why) => Load::Failed(why),
                });
            }
            Sent::List(hub) if ours(&hub) => {
                screen.published = match result {
                    Ok(CommandResult::PublishedArtifacts { artifacts }) => Load::Loaded(artifacts),
                    Ok(other) => Load::Failed(format!("unexpected answer {other:?}")),
                    Err(why) => Load::Failed(why),
                };
                let count = match &screen.published {
                    Load::Loaded(published) => published.len(),
                    _ => 0,
                };
                screen.at = screen.at.min(count.saturating_sub(1));
            }
            Sent::Unpublish(hub, artifact) if ours(&hub) => {
                screen.sending = false;
                match result {
                    Ok(_) => {
                        if let Load::Loaded(published) = &mut screen.published {
                            published.retain(|p| p.artifact_id != artifact);
                            screen.at = screen.at.min(published.len().saturating_sub(1));
                        }
                    }
                    Err(why) => self.notice = Some(format!("unpublishing: {why}")),
                }
            }
            _ => {}
        }
        Vec::new()
    }
}

/// Carries out what a prompt asked for, with what was typed.
fn submit(screen: &mut WebArtifacts, prompt: Prompt, notice: &mut Option<String>) -> Vec<Effect> {
    let Some(mut settings) = screen.settings().cloned() else {
        return Vec::new();
    };
    let text = prompt.text.trim().to_owned();
    match prompt.field {
        Field::Listen => settings.listen = given(&text),
        Field::PublicUrl => settings.public_url = given(&text),
        Field::Retention if text.is_empty() => settings.retention_days = None,
        Field::Retention => match text.parse::<u32>() {
            Ok(days) if days > 0 => settings.retention_days = Some(days),
            _ => {
                *notice = Some(format!("retention: {text} is not a number of days"));
                screen.prompt = Some(Prompt {
                    field: Field::Retention,
                    text,
                });
                return Vec::new();
            }
        },
        Field::Bucket if text.is_empty() => settings.storage = WebArtifactStorage::Disk,
        Field::Bucket => {
            let endpoint = match &settings.storage {
                WebArtifactStorage::S3 { endpoint, .. } => endpoint.clone().unwrap_or_default(),
                WebArtifactStorage::Disk => String::new(),
            };
            screen.prompt = Some(Prompt {
                field: Field::Endpoint { bucket: text },
                text: endpoint,
            });
            return Vec::new();
        }
        Field::Endpoint { bucket } => {
            let region = match &settings.storage {
                WebArtifactStorage::S3 { region, .. } => region.clone().unwrap_or_default(),
                WebArtifactStorage::Disk => String::new(),
            };
            screen.prompt = Some(Prompt {
                field: Field::Region {
                    bucket,
                    endpoint: given(&text),
                },
                text: region,
            });
            return Vec::new();
        }
        Field::Region { bucket, endpoint } => {
            let path_style = match &settings.storage {
                WebArtifactStorage::S3 { path_style, .. } => *path_style,
                WebArtifactStorage::Disk => true,
            };
            settings.storage = WebArtifactStorage::S3 {
                bucket,
                endpoint,
                region: given(&text),
                path_style,
            };
        }
    }
    screen.sending = true;
    vec![set(&screen.hub, settings)]
}
