//! Interactive and piped prompts for `swag new` / `swag init`.
//!
//! The template is asked for *first*, so the project name can be validated
//! against the rules of the template the user actually picked: Rust-bearing
//! templates forbid `.` in the name, and picking one after a Svelte-validated
//! name would fail late inside the scaffolder.

use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use dialoguer::{Input, Select};
use swag_corelib::{Error, ResolvedTemplate, custom_templates, project};

use crate::output::DEFAULT_TEMPLATE;

/// Ask which template to use, from the `swag templates` catalogue (built-in
/// templates first, then custom ones).
pub fn template() -> Result<ResolvedTemplate, Error> {
    let templates = project::list_templates();
    if !stdin_prompts_supported() {
        // Piped stdin: one template id or alias per line, empty = default.
        let line = read_line(&format!("Template [{DEFAULT_TEMPLATE}]"))?;
        let id = match line.as_deref() {
            None | Some("") => DEFAULT_TEMPLATE,
            Some(id) => id,
        };
        return custom_templates::resolve_id(id);
    }
    let items: Vec<String> = templates
        .iter()
        .map(|info| match &info.base {
            Some(base) => format!("{} (custom, base {base})", info.id),
            None => info.id.clone(),
        })
        .collect();
    let default = templates
        .iter()
        .position(|t| t.id == DEFAULT_TEMPLATE)
        .unwrap_or(0);
    let selection = Select::new()
        .with_prompt("Template")
        .items(&items)
        .default(default)
        .interact()
        .map_err(|e| prompt_failed("template", e))?;
    custom_templates::resolve_id(&templates[selection].id)
}

/// Ask for the project name, validated against `template`'s rules.
///
/// `default` is used for an empty answer when there is one.
pub fn project_name(template: &ResolvedTemplate, default: Option<String>) -> Result<String, Error> {
    if !stdin_prompts_supported() {
        // Piped stdin: the next line is the name, empty = default.
        let prompt = match &default {
            Some(default) => format!("Project name [{default}]"),
            None => "Project name".to_string(),
        };
        return match read_line(&prompt)? {
            Some(line) if !line.is_empty() => Ok(line),
            _ => default.ok_or_else(|| {
                Error::CommandFailed(
                    "no project name given (pass NAME, or pipe it on stdin)".to_string(),
                )
            }),
        };
    }
    let mut input = Input::<String>::new()
        .with_prompt("Project name")
        .report(false)
        .validate_with(|name: &String| {
            project::validate_project_name_resolved(template, name).map_err(|e| e.to_string())
        });
    if let Some(default) = default {
        input = input.default(default);
    }
    input.interact_text().map_err(|e| prompt_failed("input", e))
}

/// Default project name for `swag init`: the basename of the directory being
/// initialized, when the chosen template accepts it.
pub fn default_init_name(template: &ResolvedTemplate, output: Option<&Path>) -> Option<String> {
    let dir = match output {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    // `--output .` and `--output ..` have no basename of their own.
    let dir = dir.canonicalize().unwrap_or(dir);
    let name = dir.file_name()?.to_string_lossy().into_owned();
    project::validate_project_name_resolved(template, &name)
        .is_ok()
        .then_some(name)
}

/// Whether an interactive `dialoguer` prompt can run: it reads keys from
/// stdin and renders on stderr, so both must be terminals. Anything else
/// (pipes, `/dev/null`, CI) takes the plain-stdin fallback.
fn stdin_prompts_supported() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Non-interactive fallback: print `prompt` to stderr and read one line from
/// stdin. Returns `None` on EOF, `Some("")` for a blank line.
fn read_line(prompt: &str) -> Result<Option<String>, Error> {
    eprint!("{prompt}: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| Error::Io {
            context: "could not read from stdin".to_string(),
            source: e,
        })?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

/// Map a dialoguer failure (interrupted prompt, closed terminal) to a swag
/// error. The `NotConnected` case is already excluded by
/// [`stdin_prompts_supported`], so this is either EOF or Ctrl-C.
fn prompt_failed(prompt: &str, e: dialoguer::Error) -> Error {
    Error::Io {
        context: format!("could not read the {prompt} prompt"),
        source: e.into(),
    }
}
