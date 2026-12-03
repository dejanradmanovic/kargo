use std::io::IsTerminal;
use std::path::Path;

use dialoguer::{Input, Select};
use miette::Result;

use kargo_core::defaults::DEFAULT_KOTLIN_VERSION;
use kargo_core::manifest::package_name_problem;
use kargo_core::template;
use kargo_util::errors::KargoError;

/// The template a bare `kargo new <name>` scaffolds, and the one the picker
/// starts on.
const DEFAULT_TEMPLATE: &str = "jvm";

/// What to scaffold, once the arguments and the prompts agree on it.
struct Choice {
    name: String,
    template: String,
}

pub async fn exec(name: Option<&str>, template: Option<&str>) -> Result<()> {
    let registry = template::Registry::new()?;
    let choice = match name {
        Some(name) => Choice {
            name: name.to_string(),
            template: template.unwrap_or(DEFAULT_TEMPLATE).to_string(),
        },
        None => ask(&registry, template)?,
    };

    let project_dir = Path::new(&choice.name);
    if project_dir.exists() {
        return Err(KargoError::AlreadyExists {
            what: format!("Directory `{}`", choice.name),
        }
        .into());
    }

    let tmpl = registry
        .get(&choice.template)
        .ok_or_else(|| KargoError::UnknownTemplate {
            name: choice.template.clone(),
            available: registry.names().join(", "),
        })?;

    std::fs::create_dir_all(project_dir).map_err(KargoError::Io)?;

    let ctx = template::Context::new(&choice.name, DEFAULT_KOTLIN_VERSION);
    tmpl.render(project_dir, &ctx)?;

    // Not the success line: post_scaffold runs after this and closes the command.
    kargo_util::ui::status("Created", &format!("{} project `{}`", choice.template, choice.name));

    kargo_ops::ops_setup::post_scaffold(project_dir).await;

    Ok(())
}

// A pipe or a CI job has no one to answer, and scaffolding the default under a
// guessed name would be worse than saying what is missing.
fn ask(registry: &template::Registry, template: Option<&str>) -> Result<Choice> {
    if !std::io::stdin().is_terminal() {
        return Err(KargoError::Usage {
            message: "`kargo new` needs a project name when there is no terminal to ask".to_string(),
            help: "kargo new <name> [--template <template>]".to_string(),
        }
        .into());
    }

    let name = Input::<String>::new()
        .with_prompt("Project name")
        .validate_with(|typed: &String| package_name_problem(typed).map_or(Ok(()), Err))
        .interact_text()
        .map_err(interrupted)?;

    let template = match template {
        Some(template) => template.to_string(),
        None => pick(registry)?,
    };

    Ok(Choice { name, template })
}

fn pick(registry: &template::Registry) -> Result<String> {
    let templates = registry.list();
    let labels: Vec<String> = templates
        .iter()
        .map(|(name, description)| format!("{name:<8} {description}"))
        .collect();
    let start = templates
        .iter()
        .position(|(name, _)| *name == DEFAULT_TEMPLATE)
        .unwrap_or(0);

    let at = Select::new()
        .with_prompt("Template")
        .items(&labels)
        .default(start)
        .interact()
        .map_err(interrupted)?;

    Ok(templates[at].0.to_string())
}

fn interrupted(e: dialoguer::Error) -> KargoError {
    KargoError::Usage {
        message: format!("the prompt could not be read: {e}"),
        help: "kargo new <name> [--template <template>]".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_template_is_one_the_registry_has() {
        let registry = template::Registry::new().expect("the built-in templates parse");

        assert!(
            registry.get(DEFAULT_TEMPLATE).is_some(),
            "`kargo new <name>` scaffolds {DEFAULT_TEMPLATE}, and the picker starts on it"
        );
    }
}
