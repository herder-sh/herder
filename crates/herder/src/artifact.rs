//! `herder artifact`: the kit and guide for HTML artifacts, and a local preview of one in the
//! viewer that serves published artifacts.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Print how to build an HTML artifact, with or without the kit.
    Guide,
    /// Print the kit's CSS, to copy sections of it into a page's own <style>.
    Kit,
    /// Show a file in the artifact viewer on localhost, as `publish` would, until Ctrl-C.
    /// Saving the file makes a new version; reload to see it.
    Preview {
        /// The file to show: an HTML page or any other artifact.
        file: PathBuf,
        /// Where to listen.
        #[arg(long, value_name = "ADDR", default_value = "127.0.0.1:0")]
        listen: SocketAddr,
    },
}

pub fn run(command: Command) -> Result<()> {
    match command {
        Command::Guide => print!("{}", herder_daemon::artifact_kit::GUIDE),
        Command::Kit => print!("{}", herder_daemon::artifact_kit::KIT_CSS),
        Command::Preview { file, listen } => {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(preview(file, listen))?;
        }
    }
    Ok(())
}

async fn preview(file: PathBuf, listen: SocketAddr) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    let shutdown = tokio_util::sync::CancellationToken::new();
    let (url, task) =
        herder_daemon::hub::local_preview::preview(file, listener, shutdown.clone()).await?;
    println!("{url}");
    tokio::signal::ctrl_c().await?;
    shutdown.cancel();
    task.await?;
    Ok(())
}
