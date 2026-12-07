//! Command implementations.
//!
//! `dispatch` maps the parsed CLI onto [`swag_corelib`] calls; each arm is a
//! few lines of glue, and everything that is not argument parsing lives in the
//! library.

use std::path::{Path, PathBuf};

use swag_corelib::{
    Action, CustomTemplate, Error, ProjectLayout, ScaffoldOptions, Template, TemplateSource,
    custom_templates, doctor, project, projects, provenance, tasks, update, vercel,
};

use crate::cli::{Cli, Command, ProjectsCommand, ScaffoldArgs, TemplatesCommand};
use crate::output;
use crate::prompt;

/// Exit code used when `swag update --check` finds the project behind.
pub const EXIT_BEHIND: i32 = 2;

/// Run one parsed command; the returned code is the process exit status.
pub fn dispatch(cli: Cli) -> Result<i32, Error> {
    let Cli {
        json,
        colorized,
        command,
    } = cli;
    match command {
        Command::New { args, output: dest } => {
            output::banner(colorized);
            scaffold(args, dest, colorized, false)?;
        }
        Command::Init { dir, args } => {
            output::banner(colorized);
            scaffold(args, Some(dir), colorized, true)?;
        }
        Command::List => {
            if json {
                output::json(&project::list_templates())?;
            } else {
                output::templates(&project::list_templates(), colorized);
            }
        }
        Command::Templates { command } => match command {
            None | Some(TemplatesCommand::List) => {
                if json {
                    output::json(&project::list_templates())?;
                } else {
                    output::templates(&project::list_templates(), colorized);
                }
            }
            Some(TemplatesCommand::Add {
                name,
                base,
                git,
                git_ref,
                path,
                description,
                force,
            }) => {
                let base = Template::parse_id(&base)?;
                let source = match (git, path) {
                    (Some(url), None) => TemplateSource::Git { url, git_ref },
                    (None, Some(path)) => TemplateSource::Path { path },
                    _ => {
                        return Err(Error::InvalidSource(
                            name,
                            "pass exactly one of --git <url> or --path <dir>".to_string(),
                        ));
                    }
                };
                let template = CustomTemplate::new(&name, base, &description, source)?;
                custom_templates::add(template, force)?;
                println!("added template '{name}'");
            }
            Some(TemplatesCommand::Remove { name }) => {
                // Built-ins are not in the custom registry: refuse with the
                // same error shape `get` produces.
                if Template::parse_id(&name).is_ok() {
                    return Err(Error::CommandFailed(format!(
                        "cannot remove built-in template '{name}'"
                    )));
                }
                custom_templates::remove(&name)?;
                println!("removed template '{name}'");
            }
            Some(TemplatesCommand::Show { name }) => {
                show_template(&name, json)?;
            }
        },
        Command::Projects { command } => match command {
            None | Some(ProjectsCommand::List) => {
                if json {
                    output::json(&projects::list()?)?;
                } else {
                    output::projects(&projects::list()?);
                }
            }
            Some(ProjectsCommand::Add {
                name,
                path,
                template,
                owner,
            }) => {
                add_project(&name, &path, template, owner)?;
            }
            Some(ProjectsCommand::Remove { name }) => {
                projects::remove(&name)?;
                println!("removed project '{name}'");
            }
            Some(ProjectsCommand::Show { name }) => {
                let entry = projects::get(&name)?;
                if json {
                    output::json(&entry)?;
                } else {
                    output::project(&entry);
                }
            }
            Some(ProjectsCommand::Prune { dry_run }) => {
                if dry_run {
                    let stale: Vec<_> = projects::list()?
                        .into_iter()
                        .filter(|entry| !entry.path.exists())
                        .collect();
                    if stale.is_empty() {
                        println!("nothing to prune");
                    }
                    for entry in &stale {
                        println!("would prune {} ({})", entry.name, entry.path.display());
                    }
                } else {
                    let pruned = projects::prune()?;
                    if pruned.is_empty() {
                        println!("nothing to prune");
                    }
                    for entry in &pruned {
                        println!("pruned {} ({})", entry.name, entry.path.display());
                    }
                }
            }
        },
        Command::Cd { name, print } => {
            let entry = projects::get(&name)?;
            if !entry.path.exists() {
                return Err(Error::CommandFailed(format!(
                    "project '{}' points at '{}', which no longer exists (run `swag projects prune`)",
                    name,
                    entry.path.display()
                )));
            }
            projects::touch(&name)?;
            if print {
                println!("{}", entry.path.display());
            } else {
                output::enter_subshell(&entry.path)?;
            }
        }
        Command::Install {
            args,
            allow_scripts,
        } => {
            output::banner(colorized);
            // `bun install` has nothing to forward: say so instead of
            // silently dropping what the user typed after `--`.
            if !args.extra.is_empty() {
                return Err(Error::CommandFailed(
                    "`swag install` takes no extra arguments (use --web/--rust to select components)"
                        .to_string(),
                ));
            }
            let layout = ProjectLayout::detect(&args.dir)?;
            tasks::execute(&tasks::install(
                &layout,
                args.web,
                args.rust,
                allow_scripts,
            )?)?;
            println!("dependencies installed in {}", args.dir.display());
        }
        Command::Dev { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Dev, args.web, args.rust, &args.extra)?;
        }
        Command::Build { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Build, args.web, args.rust, &args.extra)?;
            println!("build OK in {}", args.dir.display());
        }
        Command::Check { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Check, args.web, args.rust, &args.extra)?;
            println!("check OK in {}", args.dir.display());
        }
        Command::Test { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Test, args.web, args.rust, &args.extra)?;
            println!("test OK in {}", args.dir.display());
        }
        Command::Preview { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Preview, args.web, args.rust, &args.extra)?;
        }
        Command::Run { args } => {
            output::banner(colorized);
            project_at(&args.dir).action(Action::Run, args.web, args.rust, &args.extra)?;
        }
        Command::Update {
            target,
            check,
            dry_run,
            force,
            prune,
            git_ref,
        } => {
            let report = update::update(&update::UpdateOptions {
                dir: update::resolve_target(&target)?,
                check_only: check,
                dry_run,
                force,
                prune,
                git_ref,
            })?;
            if json {
                output::json(&report)?;
            } else {
                output::update(&report, check || dry_run);
            }
            // "behind" is not an error, so it gets its own exit code instead
            // of colliding with failure exit code 1.
            if check && !report.up_to_date {
                return Ok(EXIT_BEHIND);
            }
        }
        Command::Vc {
            target,
            prod,
            yes,
            project,
            token,
            scope,
            team,
            env_vars,
            build_env,
            no_wait,
            force,
            timeout,
            extra,
        } => {
            output::banner(colorized);
            let dir = update::resolve_target(&target)?;
            let kind = vercel::detect_kind(&dir)?;
            for note in vercel::preflight(&dir, &kind)? {
                eprintln!("swag vc: note: {note}");
            }
            let cli = swag_corelib::Vercel::new()?;
            if !swag_corelib::Vercel::is_linked(&dir) {
                eprintln!("swag vc: not linked yet, running `vercel link` first");
                cli.link(
                    &dir,
                    &vercel::LinkOptions {
                        yes,
                        project: project.clone(),
                        token: token.clone(),
                        scope: scope.clone(),
                        team: team.clone(),
                    },
                )?;
                eprintln!("swag vc: linked {}", dir.display());
            }
            let url = cli.deploy(
                &dir,
                &vercel::DeployOptions {
                    prod,
                    yes,
                    project,
                    token,
                    scope,
                    team,
                    env: env_vars,
                    build_env,
                    no_wait,
                    force,
                    extra,
                    timeout: timeout.map(std::time::Duration::from_secs),
                },
            )?;
            println!("{url}");
        }
        Command::Doctor { target, fix } => {
            // Repair first so the report shows the post-fix state instead of
            // printing a FAIL and then "fixing" it in the same invocation.
            if fix {
                for line in doctor::fix()? {
                    if json {
                        eprintln!("fix: {line}");
                    } else {
                        println!("fix: {line}");
                    }
                }
            }
            let dir = match target {
                Some(target) => Some(update::resolve_target(&target)?),
                None => None,
            };
            let report = doctor::doctor(dir.as_deref());
            if json {
                output::json(&report)?;
            } else {
                output::doctor(&report);
            }
            if !report.healthy() {
                return Err(Error::CommandFailed(
                    "doctor found failing checks".to_string(),
                ));
            }
        }
        Command::Completions { shell } => {
            let mut command = <Cli as clap::CommandFactory>::command();
            clap_complete::generate(shell, &mut command, "swag", &mut std::io::stdout());
        }
    }
    Ok(0)
}

/// Shared implementation of `swag new` and `swag init`.
///
/// The template is resolved (prompted if missing) *before* the name so the
/// name is validated against the rules of the template that will actually be
/// used; both accept the value on stdin so `echo demo | swag new` works.
fn scaffold(
    args: ScaffoldArgs,
    destination: Option<PathBuf>,
    colorized: bool,
    init: bool,
) -> Result<(), Error> {
    let template = match args.template {
        Some(id) => custom_templates::resolve_id(&id)?,
        None => prompt::template()?,
    };
    let name = match args.name {
        Some(name) => name,
        None => {
            let default = if init {
                prompt::default_init_name(&template, destination.as_deref())
            } else {
                None
            };
            prompt::project_name(&template, default)?
        }
    };
    let scaffolded = project::scaffold(&ScaffoldOptions {
        template: template.id(),
        name,
        destination,
        git_ref: args.git_ref,
        force: args.force,
        owner: args.owner,
        no_install: args.no_install,
        no_git_init: args.no_git_init,
        init,
    })?;
    output::scaffolded(&scaffolded, init, colorized);
    output::install_result(&scaffolded.name, args.no_install, colorized);
    Ok(())
}

/// `swag projects add`: template and owner default to the project's own
/// provenance so the entry cannot be silently mislabelled.
fn add_project(
    name: &str,
    path: &Path,
    template: Option<String>,
    owner: Option<String>,
) -> Result<(), Error> {
    let recorded = provenance::load(path).ok();
    let template = match template {
        Some(id) => id,
        None => recorded
            .as_ref()
            .map(|prov| prov.template.clone())
            .ok_or_else(|| {
                Error::CommandFailed(format!(
                    "'{}' has no {} to infer the template from (pass --template <id>)",
                    path.display(),
                    provenance::PROVENANCE_FILE
                ))
            })?,
    };
    let owner = owner.or_else(|| recorded.as_ref().and_then(|prov| prov.owner.clone()));
    let resolved = custom_templates::resolve_id(&template)?;
    project::validate_project_name_resolved(&resolved, name)?;
    if let Some(owner) = owner.as_deref() {
        project::validate_owner(owner)?;
    }
    let template = resolved.id();
    let previous = projects::upsert(name, path, &template, owner.as_deref())?;
    let entry = projects::get(name)?;
    let verb = if previous.is_some() {
        "updated"
    } else {
        "added"
    };
    println!("{verb} project '{name}' → {}", entry.path.display());
    if !entry.path.exists() {
        eprintln!(
            "warning: '{}' does not exist yet (registered anyway; `swag cd`/`update` will fail until it does)",
            entry.path.display()
        );
    }
    Ok(())
}

fn show_template(name: &str, json: bool) -> Result<(), Error> {
    let custom = custom_templates::get(name);
    let builtin = Template::parse_id(name);
    match (custom, builtin) {
        (Ok(custom), _) => {
            if json {
                output::json(&custom)?;
            } else {
                println!(
                    "{}\n  base: {}\n  {}\n  {}",
                    custom.name,
                    custom.base.id(),
                    if custom.description.is_empty() {
                        "(no description)"
                    } else {
                        &custom.description
                    },
                    custom.source.describe()
                );
            }
            Ok(())
        }
        (Err(_), Ok(builtin)) => {
            let info = project::TemplateInfo {
                id: builtin.id().to_string(),
                description: builtin.description().to_string(),
                clone_url: builtin.clone_url(),
                needs_rust: builtin.needs_rust(),
                builtin: true,
                base: None,
            };
            if json {
                output::json(&info)?;
            } else {
                println!("{}\n  {}\n  {}", info.id, info.description, info.clone_url);
            }
            Ok(())
        }
        (Err(custom_err), Err(_)) => Err(custom_err),
    }
}

/// Wrap a directory as a [`swag_corelib::Project`] for the passthrough
/// commands. The template field is informational here; real metadata comes
/// from the project directory itself (`.swag.json`), falling back to the
/// default built-in when there is no provenance to read.
fn project_at(dir: &Path) -> swag_corelib::Project {
    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".to_string());
    let template = provenance::load(dir)
        .map(|prov| prov.template)
        .unwrap_or_else(|_| output::DEFAULT_TEMPLATE.to_string());
    swag_corelib::Project {
        name,
        template,
        path: dir.to_path_buf(),
    }
}
