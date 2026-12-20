//! `docs` subcommand

use abscissa_core::{Application, Command, Runnable, Shutdown, status_err};
use anyhow::Result;
use clap::Subcommand;

use crate::{
    RUSTIC_APP,
    application::constants::{RUSTIC_CONFIG_DOCS_URL, RUSTIC_DEV_DOCS_URL, RUSTIC_DOCS_URL},
};

#[derive(Command, Debug, Clone, Copy, Default, Subcommand, Runnable)]
enum DocsTypeSubcommand {
    #[default]
    /// Show the user documentation
    User,
    /// Show the development documentation
    Dev,
    /// Show the configuration documentation
    Config,
}

/// Opens the documentation in the default browser.
#[derive(Clone, Command, Default, Debug, clap::Parser)]
pub struct DocsCmd {
    #[clap(subcommand)]
    cmd: Option<DocsTypeSubcommand>,
}

impl Runnable for DocsCmd {
    fn run(&self) {
        if let Err(err) = self.inner_run() {
            status_err!("{}", err);
            RUSTIC_APP.shutdown(Shutdown::Crash);
        };
    }
}

impl DocsCmd {
    fn inner_run(&self) -> Result<()> {
        match self.cmd {
            // Default to user docs if no subcommand is provided
            Some(DocsTypeSubcommand::User) | None => {
                println!("Opening the user documentation at {RUSTIC_DOCS_URL}");
                open_docs(RUSTIC_DOCS_URL);
            }
            Some(DocsTypeSubcommand::Dev) => {
                println!("Opening the development documentation at {RUSTIC_DEV_DOCS_URL}");
                open_docs(RUSTIC_DEV_DOCS_URL);
            }
            Some(DocsTypeSubcommand::Config) => {
                println!("Opening the configuration documentation at {RUSTIC_CONFIG_DOCS_URL}");
                open_docs(RUSTIC_CONFIG_DOCS_URL);
            }
        }

        Ok(())
    }
}

/// Open `url` in the default browser, falling back to printing the URL on
/// headless systems without a desktop opener (issue #1897).
fn open_docs(url: &str) {
    if let Err(err) = open::that(url) {
        println!("Could not open a browser ({err}).");
        println!("Open the documentation manually at {url}");
    }
}
