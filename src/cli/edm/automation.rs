use std::path::PathBuf;

#[derive(clap::Args, Debug)]
pub struct AutomationArgs {
    #[command(subcommand)]
    pub command: AutomationCommand,
}

#[derive(clap::Subcommand, Debug)]
pub enum AutomationCommand {
    /// Trigger or terminate an automation workflow
    #[command(after_long_help = "\
EXAMPLE:\n  \
  nlm edm automation trigger --workflow AUTO001 --event TRIGGER \\\n    \
    --recipients user@example.com,new@example.com")]
    Trigger {
        /// Workflow identifier
        #[arg(long)]
        workflow: String,

        /// Automation action: TRIGGER (start) or TERMINATE (stop)
        #[arg(long)]
        event: String,

        /// Comma-separated recipient emails (mutually exclusive with --recipients-file)
        #[arg(long, conflicts_with = "recipients_file")]
        recipients: Option<String>,

        /// File containing recipient emails, one per line (mutually exclusive with --recipients)
        #[arg(long, conflicts_with = "recipients")]
        recipients_file: Option<PathBuf>,
    },
}
