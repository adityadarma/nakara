//! `nakara new`, `add`, `remove`, `package:add`, and `doctor`.
//!
//! The CLI owns only the application skeleton (`stubs/` of this crate).
//! Every other generated file comes from the install declaration of the
//! package that owns it (see `packages`), so official crates and
//! third-party packages are wired the same way. Lines are inserted above
//! the `nakara:*:end` markers; `remove` deletes exactly those lines and
//! deletes generated files only while they still equal their stub.

mod changes;
mod packages;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use toml_edit::{Array, DocumentMut, Item, Value};

use changes::{Changes, Order, remove_lines};
use packages::{FACADE, Graph, Package, resolve};

const CONFIG_ITEMS: &str = "// nakara:configs:end";
/// Config registries before `nakara::core::configs!` declared modules
/// above this marker.
const OLD_CONFIG_MODULES: &str = "// nakara:modules:end";
const PROVIDER_IMPORTS: &str = "// nakara:imports:end";
const PROVIDER_ITEMS: &str = "// nakara:providers:end";
const LIBRARY_MODULES: &str = "// nakara:modules:end";

/// Kept out of git in a new application: build output, local secrets, and the
/// default SQLite and local storage data.
const GITIGNORE: &str = "/target\n.env\n*.db\n*.db-shm\n*.db-wal\n*.db.migrate.lock\n/storage\n";
/// `src/main.rs` initializes logging, so the skeleton needs this feature.
const SKELETON_FEATURE: &str = "logging";
/// Profile used when the package providing the current one is removed.
const FALLBACK_PROFILE: &str = "console";

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Profile {
    Http,
    Worker,
    Scheduler,
    Console,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Worker => "worker",
            Self::Scheduler => "scheduler",
            Self::Console => "console",
        }
    }

    /// The facade feature whose package provides this profile.
    pub fn feature(self) -> Option<&'static str> {
        match self {
            Self::Http => Some("http"),
            Self::Worker => Some("queue"),
            Self::Scheduler => Some("schedule"),
            Self::Console => None,
        }
    }
}

/// Where a generated project gets the `nakara` facade crate.
#[derive(Clone, Debug)]
pub enum NakaraSource {
    Registry {
        version: String,
    },
    /// A local checkout of the `nakara` repository root, relative to the current directory.
    Path(PathBuf),
    Git {
        url: String,
        reference: Option<GitReference>,
    },
}

#[derive(Clone, Debug)]
pub enum GitReference {
    Branch(String),
    Tag(String),
    Rev(String),
}

impl NakaraSource {
    /// Makes a `Path` source absolute so the generated manifest does not
    /// depend on where the project is built from.
    fn absolute(self, base: &Path) -> Result<Self> {
        match self {
            Self::Path(path) => {
                let absolute = base
                    .join(&path)
                    .canonicalize()
                    .with_context(|| format!("--nakara-path {} not found", path.display()))?;
                Ok(Self::Path(absolute))
            }
            other => Ok(other),
        }
    }

    fn dependency(&self) -> String {
        match self {
            Self::Registry { version } => format!("version = {version:?}"),
            Self::Path(path) => format!("path = {:?}", path.to_string_lossy()),
            Self::Git { url, reference } => {
                let mut source = format!("git = {url:?}");
                match reference {
                    Some(GitReference::Branch(name)) => {
                        source.push_str(&format!(", branch = {name:?}"))
                    }
                    Some(GitReference::Tag(name)) => source.push_str(&format!(", tag = {name:?}")),
                    Some(GitReference::Rev(name)) => source.push_str(&format!(", rev = {name:?}")),
                    None => {}
                }
                source
            }
        }
    }
}

pub struct NewProject {
    pub name: String,
    pub profile: Profile,
    pub features: Vec<String>,
    pub drivers: Vec<String>,
    pub source: NakaraSource,
}

/// What a command changed, or would change with `--dry-run`.
#[derive(Debug)]
pub struct Report {
    pub features: Vec<String>,
    pub changes: Vec<String>,
    pub notes: Vec<String>,
}

/// One driver choice exposed by an installed package's metadata.
#[derive(Debug, Clone)]
pub struct DriverChoice {
    pub package: String,
    pub name: String,
    pub features: Vec<String>,
    pub dependencies: std::collections::BTreeMap<String, packages::DriverDependency>,
    /// Only one driver of this package can be chosen.
    pub exclusive: bool,
    /// The driver used when none is chosen.
    pub default: bool,
}

/// Reads every facade feature and every declared driver from this application.
/// The catalog resolves all facade features only for metadata discovery; it
/// does not change the project's manifest.
pub fn catalog(root: &Path) -> Result<(Vec<String>, Vec<DriverChoice>)> {
    let manifest = fs::read_to_string(root.join("Cargo.toml"))?;
    let graph = resolve(&manifest, root)?;
    let all: BTreeSet<String> = graph.available().into_iter().map(str::to_owned).collect();
    let graph = resolve(&write_features(&manifest, &all)?, root)?;
    let features = pickable(&graph);
    let drivers = graph
        .drivers()
        .into_iter()
        .map(|entry| DriverChoice {
            package: entry.package.trim_start_matches("nakara-").to_owned(),
            name: entry.name.to_owned(),
            features: entry.driver.features.clone(),
            dependencies: entry.driver.dependencies.clone(),
            exclusive: entry.exclusive,
            default: entry.default,
        })
        .collect();
    Ok((features, drivers))
}

/// Adds third-party dependencies required by selected driver implementations
/// to the application manifest. Existing application-owned entries are never
/// overwritten.
pub fn install_driver_dependencies(root: &Path, selections: &[String]) -> Result<Vec<String>> {
    let (_, drivers) = catalog(root)?;
    let mut document: DocumentMut = fs::read_to_string(root.join("Cargo.toml"))?.parse()?;
    let dependencies = document["dependencies"]
        .as_table_like_mut()
        .context("Cargo.toml requires a [dependencies] table")?;
    let mut changed = Vec::new();
    for selection in selections {
        let (package, name) = selection
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("driver `{selection}` must be crate=driver"))?;
        let driver = drivers
            .iter()
            .find(|driver| driver.package == package && driver.name == name)
            .ok_or_else(|| anyhow::anyhow!("unknown driver `{selection}`"))?;
        for (dependency, spec) in &driver.dependencies {
            if dependencies.contains_key(dependency) {
                continue;
            }
            let mut inline = toml_edit::InlineTable::new();
            inline.insert("version", Value::from(spec.version.as_str()));
            if !spec.features.is_empty() {
                let mut features = Array::new();
                for feature in &spec.features {
                    features.push(feature.as_str());
                }
                inline.insert("features", Value::Array(features));
            }
            if let Some(default_features) = spec.default_features {
                inline.insert("default-features", Value::from(default_features));
            }
            dependencies.insert(dependency, Item::Value(Value::InlineTable(inline)));
            changed.push(format!(
                "add dependency {dependency} for driver {selection}"
            ));
        }
    }
    if !changed.is_empty() {
        fs::write(root.join("Cargo.toml"), document.to_string())?;
    }
    Ok(changed)
}

/// Features a person chooses between. Connector features are left out: the
/// CLI turns them on once the features they connect are on.
fn pickable(graph: &Graph) -> Vec<String> {
    graph
        .available()
        .into_iter()
        .filter(|feature| !graph.is_bridge(feature))
        .map(str::to_owned)
        .collect()
}

/// Catalog used before `new` has created a manifest. `source` has the same
/// meaning as `NewProject::source`.
pub fn new_catalog(base: &Path, source: &NakaraSource) -> Result<(Vec<String>, Vec<DriverChoice>)> {
    let source = source.clone().absolute(base)?;
    let initial = BTreeSet::from([SKELETON_FEATURE.to_owned()]);
    let manifest = project_manifest("nakara-catalog", "console", &source, &initial);
    let graph = resolve(&manifest, base)?;
    let all: BTreeSet<String> = graph.available().into_iter().map(str::to_owned).collect();
    let graph = resolve(&write_features(&manifest, &all)?, base)?;
    let features = pickable(&graph);
    let drivers = graph
        .drivers()
        .into_iter()
        .map(|entry| DriverChoice {
            package: entry.package.trim_start_matches("nakara-").to_owned(),
            name: entry.name.to_owned(),
            features: entry.driver.features.clone(),
            dependencies: entry.driver.dependencies.clone(),
            exclusive: entry.exclusive,
            default: entry.default,
        })
        .collect();
    Ok((features, drivers))
}

/// Returns facade features required by choices from a catalog. This variant
/// lets `new` resolve driver selections before a project exists.
pub fn driver_features_from_catalog(
    drivers: &[DriverChoice],
    selections: &[String],
) -> Result<Vec<String>> {
    let mut features = BTreeSet::new();
    let mut exclusive: std::collections::BTreeMap<&str, &str> = Default::default();
    for selection in selections {
        let (package, name) = selection
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("driver `{selection}` must be crate=driver"))?;
        let driver = drivers
            .iter()
            .find(|driver| driver.package == package && driver.name == name)
            .ok_or_else(|| anyhow::anyhow!("unknown driver `{selection}`"))?;
        if driver.exclusive
            && let Some(first) = exclusive.insert(package, name)
            && first != name
        {
            bail!("`{package}` takes one driver; got `{first}` and `{name}`");
        }
        features.extend(driver.features.iter().cloned());
    }
    Ok(features.into_iter().collect())
}

/// Converts `crate=driver` selections to the facade features they require.
pub fn driver_features(root: &Path, selections: &[String]) -> Result<Vec<String>> {
    let (_, drivers) = catalog(root)?;
    driver_features_from_catalog(&drivers, selections)
}

/// Creates the project `options.name` inside `parent`.
pub fn create(parent: &Path, options: NewProject) -> Result<PathBuf> {
    validate_project_name(&options.name)?;
    let root = parent.join(&options.name);
    if root.exists() {
        bail!("project already exists: {}", root.display());
    }
    let mut features = BTreeSet::from([SKELETON_FEATURE.to_owned()]);
    features.extend(options.profile.feature().map(str::to_owned));
    features.extend(options.features);
    let source = options.source.absolute(parent)?;
    let manifest = |features: &BTreeSet<String>| {
        project_manifest(&options.name, options.profile.name(), &source, features)
    };
    let graph = resolve(&manifest(&features), parent)?;
    for feature in &features {
        graph.validate_feature(feature)?;
    }
    graph.add_implied(&mut features);
    graph.add_bridges(&mut features, &BTreeSet::new());
    graph.add_default_drivers(&mut features);

    let mut changes = Changes::new(&root);
    changes.write(".gitignore", GITIGNORE.into());
    changes.write("Cargo.toml", manifest(&features));
    changes.write(
        "src/main.rs",
        "#[tokio::main]\nasync fn main() -> anyhow::Result<()> {\n    app::run().await\n}\n".into(),
    );
    changes.write("src/lib.rs", include_str!("../../stubs/lib.rs").into());
    changes.write(
        "src/config/mod.rs",
        include_str!("../../stubs/config/mod.rs").into(),
    );
    changes.write(
        "src/config/app.rs",
        include_str!("../../../crates/core/stubs/config/app.rs").into(),
    );
    changes.write(
        "src/config/logging.rs",
        include_str!("../../../crates/core/stubs/config/logging.rs").into(),
    );
    changes.write(
        "src/providers/mod.rs",
        include_str!("../../stubs/providers/mod.rs").into(),
    );
    changes.write(
        ".env.example",
        "# Level and per-target directives, for example info,nakara_database=warn.\nLOG_LEVEL=info\n# compact, pretty, or json.\nLOG_FORMAT=compact\n# auto, always, or never.\nLOG_COLOR=auto\n# Generate with: openssl rand -base64 48 | tr -d '\\n'\nAPP_KEY=replace-with-a-random-secret-at-least-32-bytes\n# IANA timezone name, for example Asia/Jakarta. Defaults to UTC.\nAPP_TIMEZONE=UTC\n".into(),
    );
    let (package, profile) = graph.profile(options.profile.name())?;
    changes.write("src/kernel.rs", package.stub(&profile.kernel).into());
    changes.write("src/modules/mod.rs", package.stub(&profile.modules).into());
    for package in &graph.packages {
        connect(&mut changes, &graph, &[&graph], package, &options.drivers)?;
    }
    changes.commit()?;
    install_driver_dependencies(&root, &options.drivers)?;
    Ok(root)
}

pub fn add_features(
    root: &Path,
    additions: &[String],
    drivers: &[String],
    dry_run: bool,
) -> Result<Report> {
    let mut changes = Changes::new(root);
    let manifest = read_manifest(&changes)?;
    let mut features = read_features(&manifest)?;
    let before = resolve(&manifest, root)?;
    for feature in additions {
        before.validate_feature(feature)?;
    }
    // A connector that was already possible and is off was turned off on
    // purpose; only connectors this command makes possible are enabled.
    let declined = before.pending_bridges(&features);
    features.extend(additions.iter().cloned());
    before.add_implied(&mut features);
    let connected = before.add_bridges(&mut features, &declined);
    for bridge in &connected {
        changes.notes.push(bridge_note("enabled", &before, bridge));
    }
    let manifest = write_features(&manifest, &features)?;
    let after = resolve(&manifest, root)?;
    let mut with_defaults = features.clone();
    after.add_default_drivers(&mut with_defaults);
    let (manifest, after) = if with_defaults == features {
        (manifest, after)
    } else {
        features = with_defaults;
        let manifest = write_features(&manifest, &features)?;
        let after = resolve(&manifest, root)?;
        (manifest, after)
    };
    // Naming an enabled feature again restores wiring that is missing.
    let requested: BTreeSet<&str> = additions
        .iter()
        .flat_map(|feature| after.packages_of(feature))
        .collect();
    let profile = read_profile(&manifest)?;
    let known = [&before, &after];
    for package in &after.packages {
        let added = !before.contains(&package.name);
        if added || requested.contains(package.name.as_str()) {
            connect(&mut changes, &after, &known, package, drivers)?;
        }
        if let Some(provided) = &package.install.profile
            && added
            && profile.as_deref() != Some(provided.name.as_str())
        {
            changes.notes.push(format!(
                    "{} provides the `{}` profile; src/kernel.rs was not changed (see `nakara new --profile {}`)",
                    package.name, provided.name, provided.name
                ));
        }
    }
    sync_providers(&mut changes, &after, &known)?;
    changes.write("Cargo.toml", manifest);
    finish(changes, features, dry_run)
}

pub fn remove_features(root: &Path, removals: &[String], dry_run: bool) -> Result<Report> {
    if removals.iter().any(|feature| feature == SKELETON_FEATURE) {
        bail!(
            "`{SKELETON_FEATURE}` is part of the generated application bootstrap and cannot be removed automatically"
        );
    }
    let mut changes = Changes::new(root);
    let manifest = read_manifest(&changes)?;
    let mut features = read_features(&manifest)?;
    // Resolve with the removed features enabled, so their declarations are
    // known even when Cargo.toml no longer lists them (left-over wiring).
    let mut with_removed = features.clone();
    with_removed.extend(removals.iter().cloned());
    let before = resolve(&write_features(&manifest, &with_removed)?, root)?;
    let original = features.clone();
    for feature in removals {
        before.validate_feature(feature)?;
        features.remove(feature);
        // Driver features such as `database-sqlite` only exist for their
        // owner, so they leave with it.
        let prefix = format!("{feature}-");
        features.retain(|name| !name.starts_with(&prefix) || removals.contains(name));
    }
    // Connectors leave with any feature they connect.
    let mut gone: BTreeSet<String> = original.difference(&features).cloned().collect();
    gone.extend(removals.iter().cloned());
    before.drop_bridges(&mut features, &gone);
    for bridge in original.iter().filter(|name| {
        before.is_bridge(name) && !features.contains(*name) && !removals.contains(name)
    }) {
        changes.notes.push(bridge_note("disabled", &before, bridge));
    }
    for feature in removals {
        let dependents = before.dependents(feature, &features);
        if !dependents.is_empty() {
            bail!(
                "cannot remove `{feature}` while {} is enabled; remove those first",
                join_quoted(&dependents)
            );
        }
    }
    let mut manifest = write_features(&manifest, &features)?;
    let after = resolve(&manifest, root)?;
    let removed: Vec<&Package> = before
        .packages
        .iter()
        .filter(|package| !after.contains(&package.name))
        .collect();

    if let Some(current) = read_profile(&manifest)? {
        for package in &removed {
            let Some(profile) = &package.install.profile else {
                continue;
            };
            if profile.name != current {
                continue;
            }
            let unchanged = changes.read("src/kernel.rs")?.as_deref()
                == Some(package.stub(&profile.kernel))
                && changes.read("src/modules/mod.rs")?.as_deref()
                    == Some(package.stub(&profile.modules));
            if !unchanged {
                bail!(
                    "this project uses the `{current}` profile from {} and src/kernel.rs or src/modules/mod.rs was edited; move them to another profile by hand, set package.metadata.nakara.profile, then rerun",
                    package.name
                );
            }
            let (fallback, stub) = after.profile(FALLBACK_PROFILE)?;
            changes.write("src/kernel.rs", fallback.stub(&stub.kernel).into());
            changes.write("src/modules/mod.rs", fallback.stub(&stub.modules).into());
            manifest = write_profile(&manifest, FALLBACK_PROFILE)?;
            changes.notes.push(format!(
                "switched src/kernel.rs and src/modules/mod.rs to the `{FALLBACK_PROFILE}` profile"
            ));
        }
    }
    let known = [&before, &after];
    for package in removed.iter().rev() {
        disconnect(&mut changes, package)?;
    }
    sync_providers(&mut changes, &after, &known)?;
    // A hand-edited depends_on that still names a removed module would
    // fail at startup with "requires provider".
    if let Some(contents) = changes.read("src/providers/mod.rs")? {
        for package in &removed {
            let Some(name) = package
                .install
                .provider
                .as_ref()
                .and_then(|p| p.name.as_ref())
            else {
                continue;
            };
            let quoted = format!("{name:?}");
            if contents
                .lines()
                .any(|line| line.contains("depends_on") && line.contains(&quoted))
            {
                bail!(
                    "src/providers/mod.rs still names provider `{name}` in a depends_on list after removing {}; remove it there by hand, then rerun",
                    package.name
                );
            }
        }
    }

    // Files of removed packages are no longer compiled once their `mod`
    // lines are gone, so only the rest of `src/` is checked.
    let mut detached = Vec::new();
    for package in &removed {
        let install = &package.install;
        if let Some(config) = &install.config {
            detached.push(format!("src/config/{}.rs", config.name));
        }
        if let Some(module) = &install.module {
            detached.push(format!("src/{module}/"));
            detached.push(format!("src/{module}.rs"));
        }
        detached.extend(install.files.iter().map(|file| file.path.clone()));
    }
    for feature in removals {
        if features.contains(feature) {
            continue;
        }
        for file in changes.sources_using(&format!("nakara::{feature}"), &detached)? {
            changes.notes.push(format!(
                "{file} still uses nakara::{feature}; update it before building"
            ));
        }
    }
    if changes.read(".env")?.is_some() {
        changes
            .notes
            .push(".env was not changed; remove variables you no longer use".into());
    }
    changes.write("Cargo.toml", manifest);
    finish(changes, features, dry_run)
}

/// Runs `cargo add` (with `--path` for a local package), then wires
/// packages that the new dependency brings with an install declaration. Package code is never executed by the CLI;
/// Cargo.toml and Cargo.lock are restored if wiring fails.
pub fn add_package(
    root: &Path,
    package: &str,
    path: Option<&Path>,
    features: &[String],
) -> Result<Report> {
    if package.trim().is_empty() || package.starts_with('-') {
        bail!("invalid package name");
    }
    let manifest_path = root.join("Cargo.toml");
    let lock_path = root.join("Cargo.lock");
    let manifest = fs::read_to_string(&manifest_path)
        .with_context(|| format!("read {}", manifest_path.display()))?;
    let lock = fs::read(&lock_path).ok();
    let before = resolve(&manifest, root)?;

    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root).arg("add").arg(package);
    if let Some(path) = path {
        command.arg("--path").arg(path);
    }
    if !features.is_empty() {
        command.arg("--features").arg(features.join(","));
    }
    let status = command.status().context("run cargo add")?;
    if !status.success() {
        bail!("cargo add failed with {status}");
    }

    let wire = || -> Result<Report> {
        let mut changes = Changes::new(root);
        let manifest = read_manifest(&changes)?;
        let after = resolve(&manifest, root)?;
        let known = [&before, &after];
        for package in &after.packages {
            if !before.contains(&package.name) {
                connect(&mut changes, &after, &known, package, &[])?;
            }
        }
        sync_providers(&mut changes, &after, &known)?;
        let features = read_features(&manifest).unwrap_or_default();
        finish(changes, features, false)
    };
    wire().inspect_err(|_| {
        let _ = fs::write(&manifest_path, &manifest);
        match &lock {
            Some(lock) => {
                let _ = fs::write(&lock_path, lock);
            }
            None => {
                let _ = fs::remove_file(&lock_path);
            }
        }
    })
}

/// The enabled features, then one line per generated registration that is
/// missing for an enabled package or left over from a disabled one.
pub fn doctor(root: &Path) -> Result<String> {
    let changes = Changes::new(root);
    let manifest = read_manifest(&changes)?;
    let features = read_features(&manifest)?;
    let enabled = resolve(&manifest, root)?;
    let all: BTreeSet<String> = enabled.available().into_iter().map(str::to_owned).collect();
    let known = resolve(&write_features(&manifest, &all)?, root)?;
    let mut report = format!(
        "project: {}\nnakara features: {}\n",
        root.display(),
        features.iter().cloned().collect::<Vec<_>>().join(", ")
    );
    let config = changes.read("src/config/mod.rs")?.unwrap_or_default();
    let providers = changes.read("src/providers/mod.rs")?.unwrap_or_default();
    let library = changes.read("src/lib.rs")?.unwrap_or_default();
    let mut problems = Vec::new();
    let mut mismatches = Vec::new();
    for package in &known.packages {
        let active = enabled.contains(&package.name);
        let mut check = |present: bool, what: String| {
            if present == active {
                return;
            }
            problems.push(if active {
                format!(
                    "missing for {}: {what}; `nakara add` with its feature restores it",
                    package.name
                )
            } else {
                format!(
                    "left over from {}: {what}; `nakara remove` with its feature removes it",
                    package.name
                )
            });
        };
        let install = &package.install;
        if let Some(stub) = &install.config {
            let name = &stub.name;
            check(
                config.contains(&format!("{name}::{name}")),
                format!("config `{name}` in src/config/mod.rs"),
            );
        }
        if install.provider.is_some() {
            let names = package.imported_names();
            check(
                names.iter().any(|name| providers.contains(name.as_str())),
                format!("{} in src/providers/mod.rs", names.join(", ")),
            );
            // A generated entry whose depends_on list no longer matches the
            // enabled packages, for example after editing Cargo.toml.
            if active {
                let expected = package.entry(&package.dependencies(&enabled));
                let stale = providers
                    .lines()
                    .map(str::trim)
                    .find(|line| package.is_entry(line) && Some(*line) != expected.as_deref())
                    .map(str::to_owned);
                if let (Some(stale), Some(expected)) = (stale, expected) {
                    mismatches.push(format!(
                        "src/providers/mod.rs has `{stale}` but the enabled packages call for `{expected}`; `nakara add` with any feature updates it"
                    ));
                }
            }
        }
        if let Some(module) = &install.module {
            check(
                library
                    .lines()
                    .any(|line| line.trim() == format!("pub mod {module};")),
                format!("`pub mod {module};` in src/lib.rs"),
            );
        }
    }
    problems.extend(mismatches);
    let mut implied = features.clone();
    enabled.add_implied(&mut implied);
    for feature in implied.difference(&features) {
        problems.push(format!(
            "`{feature}` is enabled by another feature but not listed; run `nakara add {feature}`"
        ));
    }
    if let Some(profile) = read_profile(&manifest)?
        && enabled.profile(&profile).is_err()
    {
        problems.push(format!(
            "no enabled package provides the `{profile}` profile"
        ));
    }
    if problems.is_empty() {
        report.push_str("status: ok\n");
    } else {
        for problem in problems {
            report.push_str(&format!("problem: {problem}\n"));
        }
    }
    Ok(report)
}

fn finish(changes: Changes, features: BTreeSet<String>, dry_run: bool) -> Result<Report> {
    let report = Report {
        features: features.into_iter().collect(),
        changes: changes.describe(),
        notes: changes.notes.clone(),
    };
    if !dry_run {
        changes.commit()?;
    }
    Ok(report)
}

/// Names of the drivers of `package` among `crate=driver` selections.
fn chosen_drivers<'a>(package: &Package, selections: &'a [String]) -> Vec<&'a str> {
    let key = package.name.trim_start_matches("nakara-");
    selections
        .iter()
        .filter_map(|selection| selection.split_once('='))
        .filter(|(owner, _)| *owner == key)
        .map(|(_, name)| name)
        .collect()
}

/// Inserts a package's config, provider, library module, files, and env
/// keys. Lines already present are left alone, so it is idempotent.
/// `known` are the graphs whose packages may have shaped existing lines.
fn connect(
    changes: &mut Changes,
    graph: &Graph,
    known: &[&Graph],
    package: &Package,
    drivers: &[String],
) -> Result<()> {
    let install = &package.install;
    if let Some(config) = &install.config {
        let path = format!("src/config/{}.rs", config.name);
        if changes.read(&path)?.is_none()
            && let Some(contents) = package.config_stub(&chosen_drivers(package, drivers))
        {
            changes.write(&path, contents);
        }
        let later: Vec<_> = graph
            .after(&package.name)
            .filter_map(|other| other.install.config.as_ref())
            .map(|other| config_line(&other.name))
            .collect();
        if changes
            .read("src/config/mod.rs")?
            .is_some_and(|contents| contents.contains(OLD_CONFIG_MODULES))
        {
            bail!(
                "src/config/mod.rs uses the old format with separate `mod` lines; replace it with `nakara::core::configs![module::loader, ...]` ending in `{CONFIG_ITEMS}`, then rerun"
            );
        }
        changes.insert(
            "src/config/mod.rs",
            CONFIG_ITEMS,
            &config_line(&config.name),
            Order::Before(&later),
        )?;
    }
    if install.provider.is_some() {
        wire_provider(changes, package, graph, known, true)?;
    }
    if let Some(module) = &install.module {
        changes.insert(
            "src/lib.rs",
            LIBRARY_MODULES,
            &format!("pub mod {module};"),
            Order::Sorted,
        )?;
    }
    for file in &install.files {
        if changes.read(&file.path)?.is_none() {
            changes.write(&file.path, package.stub(&file.stub).into());
        }
    }
    let env_lines = package.env_lines(&chosen_drivers(package, drivers));
    if !env_lines.is_empty() {
        let env = changes.read(".env.example")?.unwrap_or_default();
        let mut lines: Vec<String> = env.lines().map(str::to_owned).collect();
        // Lines go before those of packages that install later, so `add`
        // writes the same file as `new` whichever package came first.
        let later: Vec<String> = graph
            .after(&package.name)
            .flat_map(Package::env_keys)
            .map(|key| format!("{key}="))
            .collect();
        let mut at = lines
            .iter()
            .position(|line| later.iter().any(|key| line.starts_with(key.as_str())))
            .unwrap_or(lines.len());
        for entry in &env_lines {
            let key = entry.split_once('=').map_or(entry.as_str(), |(key, _)| key);
            if !lines
                .iter()
                .any(|line| line.starts_with(&format!("{key}=")))
            {
                lines.insert(at, entry.clone());
                at += 1;
            }
        }
        changes.write(
            ".env.example",
            lines.iter().map(|line| format!("{line}\n")).collect(),
        );
    }
    Ok(())
}

/// Removes what `connect` inserted. Refuses when a file still refers to the
/// package after the generated lines are gone, which means it was edited by
/// hand; generated files that were edited are kept.
fn disconnect(changes: &mut Changes, package: &Package) -> Result<()> {
    let install = &package.install;
    if let Some(config) = &install.config {
        let name = &config.name;
        let path = "src/config/mod.rs";
        if let Some(contents) = changes.read(path)? {
            let updated = remove_lines(&contents, &[&config_line(name)]);
            if updated.contains(&format!("{name}::")) {
                bail!(
                    "{path} still uses `{name}::` after removing the generated lines; remove it by hand, then rerun"
                );
            }
            changes.write(path, updated);
        }
        changes.delete_generated_any(&format!("src/config/{name}.rs"), &package.config_stubs())?;
    }
    if let Some(provider) = &install.provider {
        let path = "src/providers/mod.rs";
        if let Some(contents) = changes.read(path)? {
            let updated: String = contents
                .lines()
                .filter(|line| {
                    let line = line.trim();
                    line != provider.import && !package.is_entry(line)
                })
                .map(|line| format!("{line}\n"))
                .collect();
            if let Some(name) = package
                .imported_names()
                .into_iter()
                .find(|name| updated.contains(name.as_str()))
            {
                bail!(
                    "{path} still uses {name} after removing the generated lines; remove it by hand, then rerun"
                );
            }
            changes.write(path, updated);
        }
    }
    if let Some(module) = &install.module
        && let Some(contents) = changes.read("src/lib.rs")?
    {
        changes.write(
            "src/lib.rs",
            remove_lines(&contents, &[&format!("pub mod {module};")]),
        );
    }
    for file in install.files.iter().rev() {
        changes.delete_generated(&file.path, package.stub(&file.stub))?;
    }
    let env_keys = package.env_keys();
    if !env_keys.is_empty()
        && let Some(env) = changes.read(".env.example")?
    {
        let keys: Vec<String> = env_keys.iter().map(|key| format!("{key}=")).collect();
        let updated: String = env
            .lines()
            .filter(|line| !keys.iter().any(|key| line.starts_with(key.as_str())))
            .map(|line| format!("{line}\n"))
            .collect();
        changes.write(".env.example", updated);
    }
    Ok(())
}

/// Puts the provider entry of `package` in `src/providers/mod.rs` with the
/// `depends_on` list `graph` calls for. A line the CLI generated earlier,
/// with whichever packages `known` had, is rewritten in place; with
/// `insert`, a missing entry is added. A hand-edited entry is kept, with a
/// note when its dependencies changed.
fn wire_provider(
    changes: &mut Changes,
    package: &Package,
    graph: &Graph,
    known: &[&Graph],
    insert: bool,
) -> Result<()> {
    let (Some(provider), Some(expected)) = (
        package.install.provider.as_ref(),
        package.entry(&package.dependencies(graph)),
    ) else {
        return Ok(());
    };
    let path = "src/providers/mod.rs";
    if let Some(contents) = changes.read(path)? {
        if let Some(current) = contents
            .lines()
            .map(str::trim)
            .find(|line| package.is_entry(line))
        {
            if current != expected {
                let current = current.to_owned();
                changes.replace(path, &current, &expected)?;
            }
            return Ok(());
        }
        if !insert {
            let changed = known
                .iter()
                .any(|other| package.dependencies(other) != package.dependencies(graph));
            if changed
                && package
                    .imported_names()
                    .iter()
                    .any(|name| contents.contains(name.as_str()))
            {
                changes.notes.push(format!(
                    "{path}: the {} entry was edited, so its depends_on list was not updated; it should be `{}`",
                    package.imported_names().join(", "),
                    expected
                ));
            }
            return Ok(());
        }
    }
    if !insert {
        return Ok(());
    }
    // An entry split over several lines (formatted by hand) is not
    // recognized; inserting another would register the module twice.
    let contents = changes.read(path)?.unwrap_or_default();
    if let Some(name) = package.imported_names().into_iter().find(|name| {
        contents
            .lines()
            .any(|line| line.trim() != provider.import && line.contains(name.as_str()))
    }) {
        changes.notes.push(format!(
            "{path} already uses {name} in an entry the CLI does not recognize; check that it is `{expected}`"
        ));
        return Ok(());
    }
    // Entries of packages that come later, as they appear in the file.
    let later: Vec<String> = changes
        .read(path)?
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| graph.after(&package.name).any(|other| other.is_entry(line)))
        .map(str::to_owned)
        .collect();
    changes.insert(path, PROVIDER_IMPORTS, &provider.import, Order::Sorted)?;
    changes.insert(path, PROVIDER_ITEMS, &expected, Order::Before(&later))
}

/// Brings every generated provider entry of `graph`'s packages up to date
/// with the packages present in `graph`.
fn sync_providers(changes: &mut Changes, graph: &Graph, known: &[&Graph]) -> Result<()> {
    for package in &graph.packages {
        wire_provider(changes, package, graph, known, false)?;
    }
    Ok(())
}

/// The `configs!` entry of config `name`, whose loader has the same name.
fn config_line(name: &str) -> String {
    format!("{name}::{name},")
}

fn project_manifest(
    name: &str,
    profile: &str,
    source: &NakaraSource,
    features: &BTreeSet<String>,
) -> String {
    let features = features
        .iter()
        .map(|feature| format!("{feature:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let source = source.dependency();
    format!(
        "[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n# `nakara remove` uses the profile to switch src/kernel.rs when the\n# package providing it is removed.\n[package.metadata.nakara]\nprofile = {profile:?}\n\n# Every application library is `app`, so `src/main.rs` is the same in all projects.\n[lib]\nname = \"app\"\n\n[dependencies]\n{FACADE} = {{ {source}, default-features = false, features = [{features}] }}\ntokio = {{ version = \"1\", features = [\"full\"] }}\nanyhow = \"1\"\n# Job payloads and JSON responses use serde types.\nserde = {{ version = \"1\", features = [\"derive\"] }}\nserde_json = \"1\"\n"
    )
}

fn read_manifest(changes: &Changes) -> Result<String> {
    changes.read("Cargo.toml")?.context("Cargo.toml not found")
}

fn read_features(manifest: &str) -> Result<BTreeSet<String>> {
    let document: DocumentMut = manifest.parse()?;
    let features = document["dependencies"][FACADE]["features"]
        .as_array()
        .with_context(|| format!("dependencies.{FACADE}.features must be an array"))?;
    Ok(features
        .iter()
        .filter_map(|value| value.as_str())
        .map(str::to_owned)
        .collect())
}

fn write_features(manifest: &str, features: &BTreeSet<String>) -> Result<String> {
    let mut document: DocumentMut = manifest.parse()?;
    let dependency = document["dependencies"][FACADE]
        .as_inline_table_mut()
        .with_context(|| format!("dependencies.{FACADE} must be an inline table"))?;
    let mut updated = Array::new();
    for feature in features {
        updated.push(feature.as_str());
    }
    dependency.insert("features", toml_edit::Value::Array(updated));
    Ok(document.to_string())
}

fn read_profile(manifest: &str) -> Result<Option<String>> {
    let document: DocumentMut = manifest.parse()?;
    Ok(document
        .get("package")
        .and_then(|package| package.get("metadata"))
        .and_then(|metadata| metadata.get("nakara"))
        .and_then(|nakara| nakara.get("profile"))
        .and_then(|profile| profile.as_str())
        .map(str::to_owned))
}

fn write_profile(manifest: &str, profile: &str) -> Result<String> {
    let mut document: DocumentMut = manifest.parse()?;
    document["package"]["metadata"]["nakara"]["profile"] = toml_edit::value(profile);
    Ok(document.to_string())
}

fn validate_project_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        || !name.starts_with(|c: char| c.is_ascii_lowercase())
    {
        bail!(
            "project name must start with a lowercase letter and contain only lowercase letters, digits, - or _"
        );
    }
    Ok(())
}

fn bridge_note(action: &str, graph: &Graph, bridge: &str) -> String {
    format!(
        "{action} `{bridge}` (connects {})",
        join_quoted(&graph.bridge_needs(bridge))
    )
}

fn join_quoted(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("`{item}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[path = "../../tests/unit/project.rs"]
mod tests;
