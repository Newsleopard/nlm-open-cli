//! `nlm mcp` subcommand group for agent-friendly MCP tool discovery and invocation.

#[derive(clap::Args, Debug)]
#[command(
    long_about = "MCP (Model Context Protocol) tool discovery and invocation.\n\n\
    AI agents can use 'nlm mcp tools' to list all available tools with their descriptions\n\
    and parameter schemas, then 'nlm mcp call <tool_name>' to invoke any tool.\n\n\
    Authenticates with OAuth 2.1 Bearer token via NL_MCP_ACCESS_TOKEN, --mcp-access-token, or\n\
    `nlm config set mcp_access_token <token>` (default base URL: https://mcp.newsleopard.com;\n\
    nlm sends JSON-RPC requests to /mcp)."
)]
pub struct McpArgs {
    #[command(subcommand)]
    pub command: McpCommand,
}

#[derive(clap::Subcommand, Debug)]
pub enum McpCommand {
    /// List all available MCP tools with descriptions
    #[command(after_long_help = "EXAMPLE:\n  nlm mcp tools\n\n  \
        Returns a JSON array of available tools, each with name, description, and inputSchema.")]
    Tools,

    /// Call any MCP tool by name
    #[command(after_long_help = "\
EXAMPLES:\n  \
  # Call with JSON string\n  \
  nlm mcp call analyze_campaign '{\"campaign_sn\":\"CAM12345\"}'\n\n  \
  # Call with --json flag\n  \
  nlm mcp call analyze_campaign --json '{\"campaign_sn\":\"CAM12345\"}'\n\n  \
  # Call with key=value pairs\n  \
  nlm mcp call analyze_campaign --arg campaign_sn=CAM12345\n\n  \
  # Call with no arguments\n  \
  nlm mcp call get_best_send_time")]
    Call {
        /// Tool name (e.g. analyze_campaign, compare_campaigns)
        tool_name: String,

        /// Tool arguments as a JSON string (e.g. '{"campaign_sn":"CAM12345"}')
        #[arg(default_value = "{}", conflicts_with = "json")]
        json_args: String,

        /// Alternative: pass tool arguments as a JSON string via --json
        #[arg(long = "json", conflicts_with = "kv_args")]
        json: Option<String>,

        /// Alternative: pass arguments as key=value pairs (repeatable)
        #[arg(long = "arg", num_args = 1)]
        kv_args: Vec<String>,
    },
}
