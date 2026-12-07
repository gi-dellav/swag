//! Human and JSON rendering for the CLI.
//!
//! Everything here writes to stdout/stderr and returns nothing but errors, so
//! the command handlers stay free of formatting detail.

use std::io::IsTerminal;
use std::path::Path;

use colorized::{Color, Colors};
use swag_corelib::{Error, Project};

/// Whether the banner should emit ANSI codes: `--colorized` forces it on,
/// otherwise colors are on when stderr is a TTY (the banner goes to stderr).
fn banner_colorized(force: bool) -> bool {
    force || std::io::stderr().is_terminal()
}

/// Whether stdout color output is wanted.
pub fn stdout_colorized(force: bool) -> bool {
    force || std::io::stdout().is_terminal()
}

/// Print `⬢ SWAG {version}` in light blue to stderr.
pub fn banner(force_color: bool) {
    let banner = format!("⬢ SWAG {}", env!("CARGO_PKG_VERSION"));
    if banner_colorized(force_color) {
        eprintln!("{}", banner.color(Colors::BrightBlueFg));
    } else {
        eprintln!("{banner}");
    }
}

/// Render any serializable report as pretty JSON on stdout.
pub fn json<T: serde::Serialize>(value: &T) -> Result<(), Error> {
    let rendered = serde_json::to_string_pretty(value)
        .map_err(|e| Error::Internal(format!("could not render JSON: {e}")))?;
    println!("{rendered}");
    Ok(())
}

pub fn templates(list: &[swag_corelib::project::TemplateInfo], colorized: bool) {
    let colorized = stdout_colorized(colorized);
    for t in list {
        let description = if t.description.is_empty() {
            "(no description)"
        } else {
            &t.description
        };
        let base = match &t.base {
            Some(base) => format!(" (custom, base {base})"),
            None => String::new(),
        };
        if colorized {
            println!(
                "{}{}",
                t.id.color(Colors::BrightCyanFg),
                base.color(Colors::BrightMagentaFg)
            );
            println!("  {}", description.color(Colors::BrightWhiteFg));
            println!("  {}", t.clone_url.color(Colors::BlueFg));
        } else {
            println!("{}{base}\n  {description}\n  {}", t.id, t.clone_url);
        }
    }
}

pub fn projects(list: &[swag_corelib::ProjectEntry]) {
    if list.is_empty() {
        println!(
            "no projects registered (swag new auto-registers; see `swag projects add --help`)"
        );
        return;
    }
    for entry in list {
        project(entry);
    }
}

pub fn project(entry: &swag_corelib::ProjectEntry) {
    println!(
        "{} → {} (template {})",
        entry.name,
        entry.path.display(),
        entry.template
    );
}

pub fn update(report: &swag_corelib::update::UpdateReport, preview: bool) {
    let local = report
        .local_version
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| "?".to_string());
    let upstream = report
        .upstream_version
        .map(|v| format!("v{v}"))
        .unwrap_or_else(|| "?".to_string());
    if report.up_to_date {
        println!(
            "{} up to date (local {local}, upstream {upstream})",
            report.path.display()
        );
        return;
    }
    if report.applied {
        println!(
            "{} updated (now {local}, upstream {upstream})",
            report.path.display()
        );
    } else {
        println!(
            "{} behind (local {local} → upstream {upstream})",
            report.path.display()
        );
    }
    for f in &report.changed {
        println!("  M {f}");
    }
    for f in &report.added {
        println!("  A {f}");
    }
    for f in &report.removed {
        if report.pruned.iter().any(|pruned| pruned == f) {
            println!("  D {f} (deleted)");
        } else {
            println!("  D {f} (kept; re-run with --prune to delete)");
        }
    }
    if report.applied {
        println!("applied update from {}", report.template);
    } else if preview {
        println!("preview only; re-run without --check/--dry-run to apply");
    }
}

pub fn doctor(report: &swag_corelib::doctor::DoctorReport) {
    for check in &report.checks {
        let mark = match check.status {
            swag_corelib::doctor::Status::Ok => "ok",
            swag_corelib::doctor::Status::Warn => "warn",
            swag_corelib::doctor::Status::Fail => "FAIL",
        };
        if check.hint.is_empty() {
            println!("[{mark}] {}: {}", check.name, check.message);
        } else {
            println!(
                "[{mark}] {}: {} (hint: {})",
                check.name, check.message, check.hint
            );
        }
    }
}

pub fn scaffolded(project: &Project, init: bool, colorized: bool) {
    let colorized = stdout_colorized(colorized);
    let verb = if init { "initialized" } else { "created" };
    if colorized {
        println!(
            "{} {} {} {} {}",
            verb.color(Colors::BrightGreenFg),
            project.name.color(Colors::BrightWhiteFg),
            "from".color(Colors::BrightBlackFg),
            project.template.color(Colors::BrightCyanFg),
            format!("in {}", project.path.display()).color(Colors::BlueFg),
        );
        println!(
            "{} '{}' {}",
            "registered".color(Colors::BrightGreenFg),
            project.name.color(Colors::BrightWhiteFg),
            "in ~/.swag/projects.json".color(Colors::BrightBlackFg),
        );
    } else {
        println!(
            "{verb} {} from {} in {}",
            project.name,
            project.template,
            project.path.display()
        );
        println!("registered '{}' in ~/.swag/projects.json", project.name);
    }
}

pub fn install_result(project_name: &str, no_install: bool, colorized: bool) {
    if no_install {
        println!("skipped dependency install — run `swag install` in the project dir");
    } else if stdout_colorized(colorized) {
        println!(
            "{}",
            format!("installed dependencies for '{project_name}'").color(Colors::BrightGreenFg)
        );
    } else {
        println!("installed dependencies for '{project_name}'");
    }
}

/// Spawn an interactive shell with `dir` as CWD.
///
/// A child process cannot change its parent's working directory, so this is
/// a subshell: `exit` returns to the original directory.
pub fn enter_subshell(dir: &Path) -> Result<(), Error> {
    eprintln!("entering {} (exit to return)", dir.display());
    #[cfg(windows)]
    let program = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd".to_string());
    #[cfg(not(windows))]
    let program = std::env::var("SHELL").unwrap_or_else(|_| "sh".to_string());
    let status = std::process::Command::new(&program)
        .current_dir(dir)
        .status()
        .map_err(|e| Error::CommandFailed(format!("could not spawn subshell '{program}': {e}")))?;
    if status.success() {
        return Ok(());
    }
    Err(Error::CommandFailed(format!(
        "subshell in '{}' exited with {status}",
        dir.display()
    )))
}

/// Template id used when the user does not pick one.
pub const DEFAULT_TEMPLATE: &str = "svelte-clean-template";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_matches_the_builtin_id() {
        assert_eq!(DEFAULT_TEMPLATE, swag_corelib::Template::SvelteClean.id());
    }
}
