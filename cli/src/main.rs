mod progress;
mod project;

use std::{
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use progress::with_progress;
use project::{GitReference, NakaraSource, NewProject, Profile};

/// Framework release that new projects depend on by default. It is separate
/// from this CLI's own version; a test keeps it equal to the workspace version.
const FRAMEWORK_VERSION: &str = "0.1.0";

#[derive(Parser)]
#[command(
    name = "nakara",
    about = "Local development CLI",
    version,
    disable_version_flag = true
)]
struct Cli {
    /// Print version
    #[arg(short = 'v', short_alias = 'V', long = "version", action = clap::ArgAction::Version)]
    version: Option<bool>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    About,
    /// Create a new Nakara project with selected framework features.
    New {
        name: String,
        #[arg(long, value_enum, default_value_t = Profile::Http)]
        profile: Profile,
        #[arg(long = "with", value_delimiter = ',')]
        features: Vec<String>,
        /// Generate one HTTP feature module. May be repeated; only valid with
        /// `--profile http`.
        #[arg(long = "module")]
        modules: Vec<String>,
        /// Enable backend features for declared drivers, for example
        /// `--driver session=redis`. May be repeated.
        #[arg(long = "driver", value_delimiter = ',')]
        drivers: Vec<String>,
        /// Use a local checkout of the `nakara` repository root instead of crates.io.
        #[arg(long, conflicts_with_all = ["nakara_git", "nakara_version"])]
        nakara_path: Option<PathBuf>,
        /// Take the framework from a git repository instead of crates.io,
        /// for example `https://github.com/adityadarma/nakara`.
        #[arg(long, conflicts_with = "nakara_version")]
        nakara_git: Option<String>,
        /// Git branch for `--nakara-git`.
        #[arg(long, requires = "nakara_git", conflicts_with_all = ["nakara_tag", "nakara_rev"])]
        nakara_branch: Option<String>,
        /// Git tag for `--nakara-git`, for example `v0.1.0`.
        #[arg(long, requires = "nakara_git", conflicts_with_all = ["nakara_branch", "nakara_rev"])]
        nakara_tag: Option<String>,
        /// Git commit for `--nakara-git`.
        #[arg(long, requires = "nakara_git", conflicts_with_all = ["nakara_branch", "nakara_tag"])]
        nakara_rev: Option<String>,
        #[arg(long, default_value = FRAMEWORK_VERSION)]
        nakara_version: String,
    },
    /// Enable Nakara features and wire their config, provider, source
    /// registry, and .env.example keys.
    Add {
        /// Features to enable. Omit to select them interactively.
        features: Vec<String>,
        /// Enable backend features for declared drivers, for example
        /// `--driver session=redis`. May be repeated.
        #[arg(long = "driver", value_delimiter = ',')]
        drivers: Vec<String>,
        /// Show the files that would change without writing them.
        #[arg(long)]
        dry_run: bool,
    },
    /// Disable Nakara features and remove the wiring `add` generated.
    Remove {
        /// Features to disable. Omit to select them interactively.
        features: Vec<String>,
        /// Show the files that would change without writing them.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a Cargo package and copy the files its
    /// [package.metadata.nakara.install] declares. Package code is never run.
    #[command(name = "package:add")]
    PackageAdd {
        package: String,
        /// Use a local package directory instead of crates.io.
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long, value_delimiter = ',')]
        features: Vec<String>,
    },
    /// Show the current project and selected Nakara features.
    Doctor,
    /// Generate a module inside the application's src/modules.
    #[command(name = "make:module")]
    MakeModule {
        name: String,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::About => {
            println!("Nakara CLI - local scaffold; not published.");
            Ok(())
        }
        Commands::New {
            name,
            profile,
            mut features,
            modules,
            mut drivers,
            nakara_path,
            nakara_git,
            nakara_branch,
            nakara_tag,
            nakara_rev,
            nakara_version,
        } => {
            if !modules.is_empty() && !matches!(profile, Profile::Http) {
                bail!("`--module` is only available with `--profile http`");
            }
            let source = match (nakara_path, nakara_git) {
                (Some(path), _) => NakaraSource::Path(path),
                (None, Some(url)) => NakaraSource::Git {
                    url,
                    reference: nakara_branch
                        .map(GitReference::Branch)
                        .or(nakara_tag.map(GitReference::Tag))
                        .or(nakara_rev.map(GitReference::Rev)),
                },
                (None, None) => NakaraSource::Registry {
                    version: nakara_version,
                },
            };
            let parent = std::env::current_dir()?;
            let (available, declared_drivers) = with_progress(
                "Resolving Nakara packages (the first run downloads them)",
                || project::new_catalog(&parent, &source),
            )?;
            if features.is_empty() && drivers.is_empty() && modules.is_empty() {
                (features, drivers) = choose_features_and_drivers(
                    "Features to include",
                    &available,
                    &declared_drivers,
                    &profile.feature().into_iter().collect::<Vec<_>>(),
                )?;
            }
            features.extend(project::driver_features_from_catalog(
                &declared_drivers,
                &drivers,
            )?);
            let has_database = features.iter().any(|feature| feature == "database");
            let root = with_progress("Creating project", || {
                project::create(
                    &parent,
                    NewProject {
                        name,
                        profile,
                        features,
                        drivers,
                        source,
                    },
                )
            })?;
            for module in modules {
                make_module(&module, &root.join("src/modules"))?;
            }
            println!("Created {}", root.display());
            print_next_steps(&root, profile, has_database);
            Ok(())
        }
        Commands::Add {
            mut features,
            drivers,
            dry_run,
        } => {
            let root = application_root()?;
            let (available, declared_drivers) =
                with_progress("Resolving Nakara packages", || project::catalog(&root))?;
            let interactive = features.is_empty() && drivers.is_empty();
            let mut drivers = drivers;
            if interactive {
                (features, drivers) = choose_features_and_drivers(
                    "Features to add",
                    &available,
                    &declared_drivers,
                    &[],
                )?;
            }
            features.extend(project::driver_features(&root, &drivers)?);
            if features.is_empty() {
                bail!("no features or drivers selected");
            }
            let mut report = project::add_features(&root, &features, &drivers, dry_run)?;
            if !dry_run {
                report
                    .changes
                    .extend(project::install_driver_dependencies(&root, &drivers)?);
            }
            print_report(&report, dry_run);
            Ok(())
        }
        Commands::Remove {
            mut features,
            dry_run,
        } => {
            let root = application_root()?;
            if features.is_empty() {
                let (available, _) =
                    with_progress("Resolving Nakara packages", || project::catalog(&root))?;
                features = choose("Features to remove", &available)?;
            }
            if features.is_empty() {
                bail!("no features selected");
            }
            let report = project::remove_features(&root, &features, dry_run)?;
            print_report(&report, dry_run);
            Ok(())
        }
        Commands::PackageAdd {
            package,
            path,
            features,
        } => {
            let path = match path {
                Some(path) => Some(std::env::current_dir()?.join(path)),
                None => None,
            };
            let report =
                project::add_package(&application_root()?, &package, path.as_deref(), &features)?;
            print_report(&report, false);
            Ok(())
        }
        Commands::Doctor => {
            print!("{}", project::doctor(&application_root()?)?);
            Ok(())
        }
        Commands::MakeModule { name } => {
            let root = application_root()?;
            if !project::is_http_profile(&root)? {
                bail!("`make:module` generates HTTP routes; use it only in an HTTP profile");
            }
            make_module(&name, &root.join("src/modules"))
        }
    }
}

/// What to run after `nakara new`: `cargo run` starts the profile's default
/// command (`serve`, `queue:work`, `schedule:work`, or the command list).
fn print_next_steps(root: &Path, profile: Profile, has_database: bool) {
    let folder = root.file_name().map_or_else(
        || root.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    println!("\nNext steps:");
    println!("  cd {folder}");
    println!("  cp .env.example .env");
    if has_database {
        println!("  cargo run -- migrate");
    }
    let what = match profile {
        Profile::Http => "start the HTTP server",
        Profile::Worker => "start the queue worker",
        Profile::Scheduler => "start the scheduler",
        Profile::Console => "list the available commands",
    };
    println!("  cargo run    # {what}");
}

fn print_report(report: &project::Report, dry_run: bool) {
    for change in &report.changes {
        if dry_run {
            println!("would {change}");
        } else {
            println!("{change}");
        }
    }
    for note in &report.notes {
        println!("note: {note}");
    }
    println!("nakara features: {}", report.features.join(", "));
}

/// Pick zero or more options. A terminal gets a checkbox list (space toggles,
/// enter confirms); piped input falls back to numbered lines so scripts keep
/// working.
fn choose(title: &str, options: &[String]) -> Result<Vec<String>> {
    if options.is_empty() {
        return Ok(Vec::new());
    }
    if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
        return choose_numbered(title, options);
    }
    let picked = dialoguer::MultiSelect::new()
        .with_prompt(format!("{title} (space to select, enter to confirm)"))
        .items(options)
        .max_length(14)
        .interact_opt()?
        .ok_or_else(|| anyhow::anyhow!("selection cancelled"))?;
    Ok(picked
        .into_iter()
        .map(|index| options[index].clone())
        .collect())
}

/// Pick at least one option. `defaults` marks the options that start ticked.
/// A terminal asks again until something is ticked; piped input uses numbered
/// lines, where empty input keeps the defaults.
fn choose_some(title: &str, options: &[String], defaults: &[bool]) -> Result<Vec<String>> {
    if options.is_empty() {
        return Ok(Vec::new());
    }
    let fallback = || -> Vec<String> {
        let picked: Vec<String> = options
            .iter()
            .zip(defaults)
            .filter(|(_, on)| **on)
            .map(|(option, _)| option.clone())
            .collect();
        if picked.is_empty() {
            options[..1].to_vec()
        } else {
            picked
        }
    };
    if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
        let picked = choose_numbered(title, options)?;
        return Ok(if picked.is_empty() {
            fallback()
        } else {
            picked
        });
    }
    loop {
        let picked = dialoguer::MultiSelect::new()
            .with_prompt(format!(
                "{title} (space to select, enter to confirm, at least one)"
            ))
            .items(options)
            .defaults(defaults)
            .max_length(14)
            .interact_opt()?
            .ok_or_else(|| anyhow::anyhow!("selection cancelled"))?;
        if !picked.is_empty() {
            return Ok(picked
                .into_iter()
                .map(|index| options[index].clone())
                .collect());
        }
        eprintln!("Pick at least one driver for {title}.");
    }
}

/// Pick one option. A terminal gets a single-choice list that starts on
/// `default`; piped input uses numbered lines, where empty input picks none.
fn choose_one(title: &str, options: &[String], default: usize) -> Result<Option<String>> {
    if options.is_empty() {
        return Ok(None);
    }
    if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
        let mut picked = choose_numbered(title, options)?;
        if picked.len() > 1 {
            bail!("{title}: choose one of {}", options.join(", "));
        }
        return Ok(picked.pop());
    }
    let index = dialoguer::Select::new()
        .with_prompt(format!("{title} (enter to confirm)"))
        .items(options)
        .default(default)
        .interact_opt()?
        .ok_or_else(|| anyhow::anyhow!("selection cancelled"))?;
    Ok(Some(options[index].clone()))
}

/// Select zero or more numbered options. Empty input keeps the current set
/// empty; this makes the prompt usable for crates that have no driver choice.
fn choose_numbered(title: &str, options: &[String]) -> Result<Vec<String>> {
    println!("{title} (comma-separated numbers; empty for none):");
    for (index, option) in options.iter().enumerate() {
        println!("  {}. {option}", index + 1);
    }
    print!("> ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let mut selected = Vec::new();
    for number in input
        .trim()
        .split(',')
        .filter(|value| !value.trim().is_empty())
    {
        let index: usize = number
            .trim()
            .parse()
            .with_context(|| format!("invalid selection `{number}`"))?;
        let option = options
            .get(
                index
                    .checked_sub(1)
                    .ok_or_else(|| anyhow::anyhow!("selection starts at 1"))?,
            )
            .ok_or_else(|| anyhow::anyhow!("selection `{index}` is out of range"))?;
        if !selected.contains(option) {
            selected.push(option.clone());
        }
    }
    Ok(selected)
}

/// Features worth listing on their own. A feature such as `database-sqlite`
/// only selects a driver, so it is offered under `database` instead.
fn pickable_features(available: &[String], drivers: &[project::DriverChoice]) -> Vec<String> {
    available
        .iter()
        .filter(|feature| {
            !drivers.iter().any(|driver| {
                feature.starts_with(&format!("{}-", driver.package))
                    && driver.features.contains(feature)
            })
        })
        .cloned()
        .collect()
}

/// Asks for features first, then, for each chosen feature that declares
/// drivers, which of them to enable. Returns the features and the
/// `feature=driver` selections.
fn choose_features_and_drivers(
    title: &str,
    available: &[String],
    drivers: &[project::DriverChoice],
    implied: &[&str],
) -> Result<(Vec<String>, Vec<String>)> {
    let features = choose(title, &pickable_features(available, drivers))?;
    let mut selections = Vec::new();
    let asked = implied
        .iter()
        .map(|feature| feature.to_string())
        .filter(|feature| !features.contains(feature));
    for feature in features.iter().cloned().chain(asked) {
        let feature = &feature;
        let own: Vec<&project::DriverChoice> = drivers
            .iter()
            .filter(|driver| driver.package == *feature)
            .collect();
        let names: Vec<String> = own.iter().map(|driver| driver.name.clone()).collect();
        if own.iter().any(|driver| driver.exclusive) {
            let default = own.iter().position(|driver| driver.default).unwrap_or(0);
            if let Some(name) = choose_one(&format!("Driver for {feature}"), &names, default)? {
                selections.push(format!("{feature}={name}"));
            }
            continue;
        }
        let defaults: Vec<bool> = own.iter().map(|driver| driver.default).collect();
        for name in choose_some(&format!("Drivers for {feature}"), &names, &defaults)? {
            selections.push(format!("{feature}={name}"));
        }
    }
    Ok((features, selections))
}

fn application_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    locate_application(&cwd)
}

fn locate_application(cwd: &Path) -> Result<PathBuf> {
    // From an application repository, use its root; from this framework's
    // checkout, use the example application for local development.
    for root in [cwd.to_path_buf(), cwd.join("examples/app")] {
        if root.join("Cargo.toml").is_file() && root.join("src/main.rs").is_file() {
            return Ok(root);
        }
    }
    bail!("application not found; run from its root or a directory containing examples/app/")
}

fn make_module(name: &str, root: &Path) -> Result<()> {
    validate_name(name)?;
    let module = root.join(name);
    if module.exists() || root.join(format!("{name}.rs")).exists() {
        bail!("module already exists: {}", module.display());
    }
    let index = root.join("mod.rs");
    let contents =
        fs::read_to_string(&index).with_context(|| format!("read {}", index.display()))?;
    const ROUTES_MARKER: &str = "// nakara:routes:end";
    if !contents.lines().any(|line| line.trim() == ROUTES_MARKER) {
        bail!(
            "{} has no `{ROUTES_MARKER}` marker; restore the HTTP route registry before generating a module",
            index.display()
        );
    }
    let type_name = pascal(name);
    // Write to a temporary sibling and rename, so failed generation does not leave a partial module.
    let temp = PathBuf::from(format!("{}.creating", module.display()));
    if temp.exists() {
        bail!(
            "temporary module directory already exists: {}",
            temp.display()
        );
    }
    fs::create_dir(&temp)?;
    // Controllers, services, repositories, and models are added later with
    // `make:controller`, `make:service`, `make:repository`, and `make:model`.
    let source = format!(
        "use nakara::prelude::*;\n\npub struct {type_name}Routes;\n\nimpl RouteModule for {type_name}Routes {{\n    fn routes(&self, router: &mut AppRouter) {{\n        router.group(\"/{name}\", |_module| {{}});\n    }}\n}}\n"
    );
    if let Err(error) =
        fs::write(temp.join("mod.rs"), source).and_then(|_| fs::rename(&temp, &module))
    {
        let _ = fs::remove_dir_all(&temp);
        return Err(error.into());
    }
    if let Err(error) = fs::write(
        &index,
        format!(
            "{}pub mod {name};\n",
            contents.trim_end_matches('\n').to_string() + "\n"
        ),
    ) {
        eprintln!(
            "module created but could not update {}: {error}",
            index.display()
        );
        return Err(error.into());
    }
    let routes = format!("Box::new({name}::{type_name}Routes),");
    insert_route(&index, &routes)?;
    println!(
        "Created {} and registered {type_name}Routes.",
        module.display()
    );
    println!(
        "Next: `make:service|controller|repository|model --module {name} --single|--folder` in the application binary."
    );
    Ok(())
}

fn insert_route(index: &Path, route: &str) -> Result<()> {
    const MARKER: &str = "// nakara:routes:end";
    let contents =
        fs::read_to_string(index).with_context(|| format!("read {}", index.display()))?;
    if contents.lines().any(|line| line.trim() == route) {
        return Ok(());
    }
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == MARKER)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{} has no `{MARKER}` marker; add `{route}` by hand or restore the marker",
                index.display()
            )
        })?;
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{route}"));
    fs::write(index, lines.join("\n") + "\n").with_context(|| format!("write {}", index.display()))
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit() || c == '_')
        || name.ends_with('_')
        || name.contains("__")
        || ["mod", "self", "super", "crate"].contains(&name)
    {
        bail!("name must be a snake_case Rust identifier (e.g. create_posts)");
    }
    Ok(())
}

fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
        })
        .collect()
}
#[cfg(test)]
#[path = "../tests/unit/main.inc"]
mod tests;
