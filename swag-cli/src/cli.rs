//! Argument definitions.
//!
//! Pure clap-derive data: no logic lives here, so `swag --help` and the
//! library stay independent of each other. Cross-command flags (`--json`,
//! `--colorized`) are global so every command accepts them in the same
//! position instead of redeclaring them per subcommand.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Static webapp generator: scaffold bun-managed Svelte projects from templates.
#[derive(Debug, Parser)]
#[command(
    name = "swag",
    version,
    about = "Static webapp generator for the agentic era"
)]
pub struct Cli {
    /// Print machine-readable JSON where the command supports it.
    #[arg(long, global = true)]
    pub json: bool,

    /// Force colorized output (colors are on by default when the stream is a TTY).
    #[arg(long, global = true)]
    pub colorized: bool,

    /// Subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Arguments shared by `swag new` and `swag init`.
#[derive(Debug, Args)]
pub struct ScaffoldArgs {
    /// template id: [default: svelte-clean-template] (prompted when omitted).
    #[arg(short, long)]
    pub template: Option<String>,

    /// Project name (directory + package name); prompted when omitted.
    pub name: Option<String>,

    /// Clone a branch or tag instead of the default branch.
    /// (For custom git templates: wins over the registered ref.)
    #[arg(long)]
    pub git_ref: Option<String>,

    /// GitHub owner replacing `gi-dellav` in repo slugs, URLs, Pages
    /// domains and the Tauri `com.gidellav.*` bundle identifier.
    /// Also read from the SWAG_GITHUB_OWNER environment variable.
    #[arg(long, env = "SWAG_GITHUB_OWNER")]
    pub owner: Option<String>,

    /// Remove the destination first if it already exists.
    #[arg(short, long)]
    pub force: bool,

    /// Skip installing dependencies after scaffolding.
    #[arg(long)]
    pub no_install: bool,

    /// Skip the fresh `git init` after detaching template history.
    #[arg(long)]
    pub no_git_init: bool,
}

/// Arguments shared by the component-driving commands.
#[derive(Debug, Args)]
pub struct ComponentArgs {
    /// Project directory (defaults to the current directory).
    #[arg(default_value = ".")]
    pub dir: PathBuf,

    /// Only the Bun/Vite (web) component.
    #[arg(long)]
    pub web: bool,

    /// Only the Cargo/Tauri (Rust) component.
    #[arg(long)]
    pub rust: bool,

    /// Extra arguments forwarded after `--` to the script.
    #[arg(last = true)]
    pub extra: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scaffold a new project from a template.
    New {
        #[command(flatten)]
        args: ScaffoldArgs,

        /// Destination directory (defaults to <cwd>/<name>).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Scaffold into a pre-existing directory instead of creating a new one.
    ///
    /// Like `swag new`, but `<DIR>` must already exist and is used in place.
    /// A directory holding only files from a fresh GitHub repo (`.git`,
    /// `.gitignore`, `README.md`, `LICENSE`) is accepted without `--force`:
    /// `.git`, `README.md` and `LICENSE` are kept, while the template's
    /// `.gitignore` replaces the existing one. `--force` empties the
    /// directory first (the directory itself is kept).
    Init {
        /// Existing directory to scaffold into.
        dir: PathBuf,

        #[command(flatten)]
        args: ScaffoldArgs,
    },

    /// List the available templates (built-in + custom).
    #[command(alias = "list-templates")]
    List,

    /// Manage registered projects in ~/.swag/projects.json.
    Projects {
        /// Subcommand; defaults to `list` when omitted.
        #[command(subcommand)]
        command: Option<ProjectsCommand>,
    },

    /// Manage custom templates in ~/.swag/templates.json.
    Templates {
        /// Subcommand; defaults to `list` when omitted.
        #[command(subcommand)]
        command: Option<TemplatesCommand>,
    },

    /// Open a subshell in a registered project's directory.
    ///
    /// A child process cannot change the caller's working directory, so
    /// `swag cd` spawns an interactive shell with the project dir as CWD;
    /// `exit` returns to where you were. Use `--print` for scripting.
    Cd {
        /// Registered project name (see `swag projects list`).
        name: String,

        /// Print the project path instead of spawning a subshell.
        #[arg(long)]
        print: bool,
    },

    /// Install Bun and Cargo dependencies in a project directory.
    Install {
        #[command(flatten)]
        args: ComponentArgs,

        /// Run `postinstall`/lifecycle scripts (skipped by default so an
        /// untrusted template cannot execute code while installing).
        #[arg(long)]
        allow_scripts: bool,
    },

    /// Run the development servers in a project directory.
    Dev {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Production build in a project directory.
    Build {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Type-check, format-check and lint a project directory.
    Check {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Unit tests in a project directory.
    Test {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Preview the web production build in a project directory.
    Preview {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Run the production app (requires a prior `swag build`).
    Run {
        #[command(flatten)]
        args: ComponentArgs,
    },

    /// Update a scaffolded project to its template HEAD (version-aware).
    Update {
        /// Registered project name or directory (defaults to cwd).
        #[arg(default_value = ".")]
        target: String,

        /// Only report; exit 2 when an update is available.
        #[arg(long)]
        check: bool,

        /// Show what would change without writing files.
        #[arg(long)]
        dry_run: bool,

        /// Apply even with uncommitted git changes.
        #[arg(long)]
        force: bool,

        /// Delete files removed upstream (default: report only).
        #[arg(long)]
        prune: bool,

        /// Branch or tag overriding the registered ref for git templates.
        #[arg(long)]
        git_ref: Option<String>,
    },

    /// Check environment, home registries and project health.
    Doctor {
        /// Registered project name or directory (omit for env checks only).
        target: Option<String>,

        /// Safe repairs (run before the checks): create ~/.swag and prune
        /// stale registry entries.
        #[arg(long)]
        fix: bool,
    },

    /// Deploy a frontend/backend project to Vercel (preview by default).
    ///
    /// Thin wrapper over the `vercel` CLI: links the project when needed
    /// (`vercel link`) then runs `vercel deploy` from the project root, so
    /// the template's own `vercel.json` (fullstack) or framework
    /// auto-detection (frontend) drives the remote build. Desktop (Tauri)
    /// projects are refused. Auth via an existing `vercel login`,
    /// `VERCEL_TOKEN` in the environment (preferred for CI/agents), or
    /// `--token`. The first deploy of a new project is always production,
    /// even without `--prod`.
    Vc {
        /// Registered project name or directory (defaults to cwd).
        #[arg(default_value = ".")]
        target: String,

        /// Production deploy (`vercel deploy --prod`); default is preview.
        #[arg(long)]
        prod: bool,

        /// Skip prompts (`--yes`, forwarded to `link` and `deploy`).
        #[arg(long)]
        yes: bool,

        /// Vercel project name or id (`vercel link/deploy --project`).
        #[arg(long)]
        project: Option<String>,

        /// Vercel auth token (`--token`). `VERCEL_TOKEN` in the environment
        /// is inherited by the vercel CLI (preferred for CI: keeps the token
        /// out of the child process's argument list).
        #[arg(long)]
        token: Option<String>,

        /// Vercel scope slug (`--scope`).
        #[arg(long)]
        scope: Option<String>,

        /// Vercel team slug or id (`--team`).
        #[arg(long)]
        team: Option<String>,

        /// Runtime env var (`--env KEY=val`); repeatable.
        #[arg(long = "env")]
        env_vars: Vec<String>,

        /// Build-time env var (`--build-env KEY=val`); repeatable.
        #[arg(long = "build-env")]
        build_env: Vec<String>,

        /// Do not wait for the deployment to finish (`--no-wait`).
        #[arg(long = "no-wait")]
        no_wait: bool,

        /// Ignore the build cache (`--force`).
        #[arg(long)]
        force: bool,

        /// Give up after this many seconds (default: 1800).
        #[arg(long, value_name = "SECONDS")]
        timeout: Option<u64>,

        /// Extra arguments forwarded verbatim after `--` to `vercel deploy`
        /// (e.g. `-- --regions sfo1 --target=staging`).
        #[arg(last = true)]
        extra: Vec<String>,
    },

    /// Print shell completions for swag to stdout.
    Completions {
        /// Shell to generate completions for.
        shell: clap_complete::Shell,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectsCommand {
    /// List registered projects (default).
    List,
    /// Register a project directory.
    Add {
        /// Registry name for the project.
        name: String,

        /// Project directory (defaults to the current directory).
        #[arg(long, default_value = ".")]
        path: PathBuf,

        /// Template id recorded for the entry (inferred from `.swag.json`
        /// when omitted).
        #[arg(long)]
        template: Option<String>,

        /// GitHub owner recorded for the entry (inferred from `.swag.json`
        /// when omitted).
        #[arg(long)]
        owner: Option<String>,
    },
    /// Remove a project from the registry (leaves the directory alone).
    Remove {
        /// Registered project name.
        name: String,
    },
    /// Show one registered project.
    Show {
        /// Registered project name.
        name: String,
    },
    /// Drop registry entries whose directories no longer exist.
    Prune {
        /// List what would be pruned without changing the registry.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum TemplatesCommand {
    /// List custom + built-in templates (default).
    List,
    /// Register a custom template deriving from a built-in.
    Add {
        /// Registry name (lowercase, must not collide with built-ins).
        name: String,

        /// Built-in this template derives from (personalization + Rust rules).
        #[arg(long)]
        base: String,

        /// Git URL to clone at scaffold time.
        #[arg(long, conflicts_with = "path")]
        git: Option<String>,

        /// Branch or tag for `--git` (defaults to the remote default branch).
        #[arg(long, requires = "git")]
        git_ref: Option<String>,

        /// Local directory to copy at scaffold time.
        #[arg(long, conflicts_with = "git")]
        path: Option<PathBuf>,

        /// One-line description.
        #[arg(long, default_value = "")]
        description: String,

        /// Overwrite an existing entry with the same name.
        #[arg(long)]
        force: bool,
    },
    /// Remove a custom template (built-ins cannot be removed).
    Remove {
        /// Custom template name.
        name: String,
    },
    /// Show one template (built-in or custom).
    Show {
        /// Template id or custom name.
        name: String,
    },
}
