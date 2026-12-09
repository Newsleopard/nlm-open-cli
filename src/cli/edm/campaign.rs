use std::path::PathBuf;

use crate::cli::CampaignSubmitFields;

#[derive(clap::Args, Debug)]
pub struct CampaignArgs {
    #[command(subcommand)]
    pub command: CampaignCommand,
}

#[derive(clap::Subcommand, Debug)]
pub enum CampaignCommand {
    /// Submit a campaign for sending
    #[command(after_long_help = "\
EXAMPLES:\n  \
  # Send immediately to list L1\n  \
  nlm edm campaign submit --name 'March Newsletter' --lists L1 \\\n    \
    --subject 'March Updates' --from-name 'ACME' --from-address news@acme.com \\\n    \
    --html-file newsletter.html\n\n  \
  # Schedule for a specific time\n  \
  nlm edm campaign submit --name 'Promo' --lists L1,L2 --exclude-lists L3 \\\n    \
    --subject 'Sale!' --from-name 'Shop' --from-address shop@acme.com \\\n    \
    --html '<h1>50% Off</h1>' --schedule scheduled \\\n    \
    --schedule-date '2025-03-20T09:00:00' --schedule-timezone 8\n\n  \
  # Dry-run to preview the request\n  \
  nlm edm campaign submit --name Test --lists L1 --subject Hi \\\n    \
    --from-name Me --from-address me@x.com --html '<p>hi</p>' --dry-run\n\n\
NOTE: EDM uses ${FIELD_NAME} variable syntax in subject/content.")]
    Submit {
        #[command(flatten)]
        fields: CampaignSubmitFields,
    },

    /// Submit a one-time campaign to contacts from a file (no stored list)
    #[command(after_long_help = "\
EXAMPLE:\n  \
  nlm edm campaign submit-once --contacts-file contacts.csv \\\n    \
    --name 'One-time Blast' --subject 'Flash Sale' \\\n    \
    --from-name Shop --from-address shop@acme.com --html-file promo.html")]
    SubmitOnce {
        /// CSV/Excel file containing recipient contacts
        #[arg(long)]
        contacts_file: PathBuf,

        /// Campaign name
        #[arg(long)]
        name: String,

        /// Email subject line
        #[arg(long)]
        subject: String,

        /// Sender display name
        #[arg(long)]
        from_name: String,

        /// Sender email address
        #[arg(long)]
        from_address: String,

        /// HTML content as inline string
        #[arg(long, conflicts_with = "html_file")]
        html: Option<String>,

        /// Path to an HTML file
        #[arg(long, conflicts_with = "html")]
        html_file: Option<PathBuf>,

        /// Footer language: chinese, english, japanese
        #[arg(long, default_value = "chinese")]
        footer_lang: String,

        /// Preheader text
        #[arg(long)]
        preheader: Option<String>,

        /// Schedule type: immediate or scheduled
        #[arg(long, default_value = "immediate")]
        schedule: String,

        /// Schedule date (e.g. 2025-01-15T09:00:00)
        #[arg(long)]
        schedule_date: Option<String>,

        /// Schedule timezone offset (e.g. 8 for UTC+8)
        #[arg(long)]
        schedule_timezone: Option<u8>,

        /// Enable Google Analytics tracking
        #[arg(long)]
        ga: bool,

        /// Enable GA e-commerce tracking
        #[arg(long)]
        ga_ecommerce: bool,

        /// Custom utm_campaign value
        #[arg(long)]
        utm_campaign: Option<String>,

        /// Custom utm_content value
        #[arg(long)]
        utm_content: Option<String>,
    },

    /// Delete one or more campaigns
    #[command(after_long_help = "EXAMPLE:\n  nlm edm campaign delete --sns CAM001,CAM002")]
    Delete {
        /// Comma-separated campaign SNs to delete
        #[arg(long)]
        sns: String,
    },

    /// Pause a sending campaign
    #[command(after_long_help = "EXAMPLE:\n  nlm edm campaign pause --sn CAM12345")]
    Pause {
        /// Campaign SN
        #[arg(long)]
        sn: String,
    },

    /// Check campaign sending status
    #[command(after_long_help = "EXAMPLE:\n  nlm edm campaign status --sn CAM12345")]
    Status {
        /// Campaign SN
        #[arg(long)]
        sn: String,
    },

    // ── MCP-backed commands ─────────────────────────────
    /// Analyze campaign performance with AI-powered suggestions (via MCP)
    #[command(
        after_long_help = "EXAMPLE:\n  nlm edm campaign analyze --sn CAM12345\n\n  \
        Returns AI-powered performance analysis with actionable suggestions."
    )]
    Analyze {
        /// Campaign SN
        #[arg(long)]
        sn: String,
    },

    /// Compare 2-5 campaigns side by side (via MCP)
    #[command(after_long_help = "EXAMPLE:\n  nlm edm campaign compare --sns CAM001 CAM002 CAM003")]
    Compare {
        /// Campaign SNs to compare (2-5, space- or comma-separated)
        #[arg(long, num_args = 1..=5, value_delimiter = ',')]
        sns: Vec<String>,
    },

    /// Pre-flight check before creating/sending a campaign (via MCP)
    #[command(after_long_help = "EXAMPLES:\n  \
        nlm edm campaign preflight --lists L1,L2\n  \
        nlm edm campaign preflight --lists L1,L2 --from-address news@acme.com")]
    Preflight {
        /// Comma-separated target contact list SNs to validate
        #[arg(long, visible_alias = "selected-lists")]
        lists: String,

        /// Optional sender email address to validate
        #[arg(long)]
        from_address: Option<String>,
    },

    /// Search campaigns by status, keyword, or date range (via MCP)
    #[command(after_long_help = "EXAMPLES:\n  \
        nlm edm campaign find \"March newsletter\"\n  \
        nlm edm campaign find --status DRAFT\n  \
        nlm edm campaign find --keyword \"Promo\" --status COMPLETE --channel MAIL")]
    Find {
        /// Campaign name keyword (positional, or use --keyword)
        #[arg(conflicts_with = "keyword")]
        query: Option<String>,

        /// Campaign name keyword (substring match)
        #[arg(long)]
        keyword: Option<String>,

        /// Campaign status filter: DRAFT, PENDING, or COMPLETE
        #[arg(long, default_value = "COMPLETE")]
        status: String,

        /// Channel filter: MAIL or SMS
        #[arg(long)]
        channel: Option<String>,

        /// Start date (YYYY-MM-DD)
        #[arg(long)]
        start_date: Option<String>,

        /// End date (YYYY-MM-DD)
        #[arg(long)]
        end_date: Option<String>,

        /// Page number (0-indexed)
        #[arg(long)]
        page: Option<u32>,

        /// Results per page
        #[arg(long)]
        size: Option<u32>,
    },

    /// Get the best time to send campaigns (via MCP)
    #[command(after_long_help = "EXAMPLE:\n  nlm edm campaign best-time")]
    BestTime,
}
