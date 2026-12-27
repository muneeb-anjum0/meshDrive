use clap::{Parser, Subcommand, ValueEnum};
use meshdrive_core::{ChunkGenerationId, FileId, NodeId, UploadId};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "meshdrive",
    version,
    about = "Manage encrypted MeshDrive storage through a trusted coordinator"
)]
pub struct Args {
    /// Select a named profile (default: default).
    #[arg(long, global = true)]
    pub profile: Option<String>,
    /// Settings file in a private directory.
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,
    /// Coordinator HTTPS origin.
    #[arg(long, global = true)]
    pub endpoint: Option<String>,
    /// Trust this PEM root.
    #[arg(long, global = true)]
    pub ca_cert: Option<PathBuf>,
    /// Emit one JSON result.
    #[arg(long, global = true)]
    pub json: bool,
    /// Suppress human results and progress.
    #[arg(long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,
    /// Print connection stage on stderr.
    #[arg(long, global = true)]
    pub verbose: bool,
    /// Use plain output (also the default).
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Request and transfer idle timeout in seconds (1..3600).
    #[arg(long, global = true)]
    pub timeout: Option<u64>,
    #[command(subcommand)]
    pub command: Command,
}
#[derive(clap::Args)]
pub struct Page {
    #[arg(long, default_value_t = 25)]
    pub limit: u32,
    #[arg(long, default_value_t = 0)]
    pub offset: u32,
}
#[derive(clap::Args)]
pub struct Cursor {
    #[arg(long, default_value_t = 25)]
    pub limit: u32,
    #[arg(long, default_value_t = 0)]
    pub after: i64,
}
#[derive(Subcommand)]
pub enum Command {
    /// Create a profile with --endpoint and --ca-cert.
    Init,
    /// Validate and store an existing administrator credential.
    Login {
        #[arg(long, conflicts_with = "token_file")]
        token_stdin: bool,
        #[arg(long)]
        token_file: Option<PathBuf>,
    },
    /// Forget the local credential only.
    Logout,
    /// Check profile, secure probes and authenticated cluster access.
    Doctor,
    /// Show cluster, replication and recovery observations.
    Status,
    /// Upload a regular file and await a committed identity.
    Upload {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        replicas: Option<u16>,
    },
    /// Verify and publish a download atomically.
    Download {
        id: FileId,
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long)]
        overwrite: bool,
    },
    /// List a page of committed files.
    Ls(Page),
    /// Search logical filenames.
    Search {
        query: String,
        #[command(flatten)]
        page: Page,
    },
    /// Inspect file metadata with optional bounded manifest.
    Inspect {
        id: FileId,
        #[arg(long)]
        manifest: bool,
    },
    /// Rename a file.
    Rename { id: FileId, name: String },
    /// Delete one logical reference without reclaiming payloads.
    Rm {
        id: FileId,
        #[arg(long)]
        yes: bool,
    },
    /// Check readability, whole-file integrity and replica observations.
    Verify { id: FileId },
    /// Manage storage nodes.
    #[command(subcommand)]
    Nodes(Nodes),
    /// Observe jobs and request generation evaluation.
    #[command(subcommand)]
    Repairs(Repairs),
    /// Inspect user upload history.
    #[command(subcommand)]
    Transfers(Transfers),
    /// Manage local settings.
    #[command(subcommand)]
    Config(Setting),
    /// Write static shell completion code to stdout.
    Completion { shell: clap_complete::Shell },
}
#[derive(Subcommand)]
pub enum Nodes {
    /// List registered nodes.
    List(Page),
    /// Inspect a node by identity.
    Inspect { id: NodeId },
    /// Enroll a provisioned node with its coordinator-side credential path.
    Register {
        id: NodeId,
        #[arg(long)]
        name: String,
        #[arg(long)]
        url: String,
        #[arg(long)]
        credential_ref: String,
        #[arg(long)]
        failure_domain: Option<String>,
    },
    /// Start evacuation.
    Drain { id: NodeId },
    /// Check remaining dependencies and retirement gates.
    DrainStatus { id: NodeId },
    /// Restore active intent.
    CancelDrain { id: NodeId },
    /// Retire only if the coordinator confirms safety.
    Retire {
        id: NodeId,
        #[arg(long)]
        yes: bool,
    },
}
#[derive(Subcommand)]
pub enum Repairs {
    /// List jobs after a job ID, optionally by uppercase state.
    List {
        #[command(flatten)]
        page: Cursor,
        #[arg(long)]
        state: Option<String>,
    },
    /// Inspect one job and its latest attempt.
    Inspect { id: i64 },
    /// Request evaluation of one generation.
    Evaluate { id: ChunkGenerationId },
    /// Read protection of one generation.
    Protection { id: ChunkGenerationId },
    /// Show candidate classifications, without deleting anything.
    Orphans(Cursor),
}
#[derive(Subcommand)]
pub enum Transfers {
    /// List uploads.
    List(Page),
    /// Show a user upload.
    Inspect { id: UploadId },
}
#[derive(ValueEnum, Clone)]
pub enum Key {
    Endpoint,
    CaCert,
    Timeout,
}
#[derive(Subcommand)]
pub enum Setting {
    /// Show effective nonsecret settings.
    Show,
    /// Set one persisted option.
    Set { key: Key, value: String },
    /// Get an effective option.
    Get { key: Key },
    /// Check settings and CA locally.
    Validate,
}
