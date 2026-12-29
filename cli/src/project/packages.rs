//! Install declarations of the packages an application depends on.
//!
//! A package declares in `[package.metadata.nakara.install]` of its
//! Cargo.toml what `nakara new`, `add`, and `package:add` copy into an
//! application; the files live in the package's `stubs/` directory. The CLI
//! reads declarations through `cargo metadata` and never runs package code.
//! Declarations come from dependencies, so they are checked like any other
//! untrusted input: stub paths stay inside `stubs/`, generated files stay
//! inside `src/`, and inserted lines are single lines.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item};

/// The dependency whose features `nakara add` and `nakara remove` edit.
pub const FACADE: &str = "nakara";

/// Files the application skeleton owns; packages may not generate them.
const SKELETON: &[&str] = &[
    "src/main.rs",
    "src/lib.rs",
    "src/kernel.rs",
    "src/providers/mod.rs",
    "src/config/mod.rs",
    "src/modules/mod.rs",
];

const MAX_STUB_BYTES: u64 = 256 * 1024;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Install {
    /// Optional built-in driver choices shown by the CLI. Choosing one adds
    /// its facade features; the application's config still names the active
    /// driver, so more than one backend can be compiled at once.
    #[serde(default)]
    pub drivers: BTreeMap<String, Driver>,
    /// Driver enabled when the package is installed but none of its drivers
    /// is. For packages that cannot compile without one, such as a database.
    pub default_driver: Option<String>,
    /// Drivers in the order the config picks its default entry from those
    /// chosen, for example `session` (guard `web`) before `token` (guard
    /// `api`). A chosen driver not listed comes after the listed ones.
    #[serde(default)]
    pub default_order: Vec<String>,
    /// Only one of `drivers` can be chosen, for example the HTTP server. The
    /// CLI asks for a single choice and rejects a second.
    #[serde(default)]
    pub exclusive: bool,
    /// Packages whose provider and config lines come first when present.
    #[serde(default)]
    pub after: Vec<String>,
    /// `src/config/<name>.rs` from `stub`, registered in `config/mod.rs`.
    pub config: Option<ConfigStub>,
    /// Import and `vec!` entry in `src/providers/mod.rs`.
    pub provider: Option<ProviderStub>,
    /// `pub mod <module>;` in `src/lib.rs`.
    pub module: Option<String>,
    /// Further files under `src/`, created when missing.
    #[serde(default)]
    pub files: Vec<FileStub>,
    /// `KEY=value` lines for `.env.example`.
    #[serde(default)]
    pub env: Vec<String>,
    /// `src/kernel.rs` and `src/modules/mod.rs` for `nakara new`, which picks the profile from the features.
    pub profile: Option<ProfileStub>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Driver {
    /// Facade features required by this driver, for example `redis` or
    /// `storage-s3`.
    #[serde(default)]
    pub features: Vec<String>,
    /// Third-party dependencies the selected driver exposes to application
    /// code. They are copied into the application's `[dependencies]` table.
    #[serde(default)]
    pub dependencies: BTreeMap<String, DriverDependency>,
    /// Stub with the config lines of this driver. The package's config stub
    /// holds `{drivers}`, which becomes the fragments of the chosen drivers.
    pub config: Option<String>,
    /// Stub with the entries this driver adds where the config stub holds
    /// `{guards}`, for a config that lists two maps (guards and drivers).
    pub guards: Option<String>,
    /// Name of this driver's entry in the config, when it differs from the
    /// driver name (a guard such as `api`, a connection such as `pgsql`).
    /// The `default_driver`, or else the first chosen driver, gives the
    /// `{default}` of the config stub and of `env` lines.
    pub entry: Option<String>,
    /// `KEY=value` lines for `.env.example`, added when the driver is chosen.
    #[serde(default)]
    pub env: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverDependency {
    pub version: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub default_features: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigStub {
    pub name: String,
    pub stub: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderStub {
    /// The module's `Provider::name()`, used in other packages'
    /// `.depends_on(&[...])`.
    pub name: Option<String>,
    pub import: String,
    /// One `vec!` entry. `{depends_on}` in it becomes
    /// `.depends_on(&["<module>", ...])` naming the present `after`
    /// packages' modules, or nothing when none is present.
    pub entry: String,
}

/// Placeholder in `ProviderStub::entry`.
pub const DEPENDS_ON: &str = "{depends_on}";
/// Placeholders of a config stub whose drivers have `config` fragments.
/// `{default}` also works in the package's `env` lines.
pub const DRIVERS: &str = "{drivers}";
pub const GUARDS: &str = "{guards}";
pub const DEFAULT: &str = "{default}";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileStub {
    pub stub: String,
    pub path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileStub {
    pub name: String,
    pub kernel: String,
    /// `src/modules/mod.rs` of the profile. Left out when the profile
    /// creates its registries on demand, as `http` does.
    #[serde(default)]
    pub modules: Option<String>,
}

/// A resolved package with an install declaration and its stub contents.
#[derive(Debug)]
pub struct Package {
    pub name: String,
    pub install: Install,
    stubs: BTreeMap<String, String>,
}

impl Package {
    /// Provider names of the present `after` packages, sorted so the
    /// rendering does not depend on install order: what `{depends_on}`
    /// renders to in `graph`.
    pub fn dependencies<'a>(&'a self, graph: &'a Graph) -> Vec<&'a str> {
        let mut names: Vec<&str> = graph
            .packages
            .iter()
            .filter(|other| self.install.after.contains(&other.name))
            .filter_map(|other| other.install.provider.as_ref()?.name.as_deref())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The provider entry with `dependencies` filled in.
    pub fn entry(&self, dependencies: &[&str]) -> Option<String> {
        let provider = self.install.provider.as_ref()?;
        let depends_on = if dependencies.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = dependencies
                .iter()
                .map(|name| format!("{name:?}"))
                .collect();
            format!(".depends_on(&[{}])", names.join(", "))
        };
        Some(provider.entry.replace(DEPENDS_ON, &depends_on))
    }

    /// Whether `line` is this package's provider entry as the CLI renders
    /// it, with no `depends_on` or one naming any modules. Any other line,
    /// for example one with an added `.extend(..)`, was edited by hand.
    pub fn is_entry(&self, line: &str) -> bool {
        let Some(provider) = &self.install.provider else {
            return false;
        };
        let Some((prefix, suffix)) = provider.entry.split_once(DEPENDS_ON) else {
            return line == provider.entry;
        };
        let Some(middle) = line
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
        else {
            return false;
        };
        if middle.is_empty() {
            return true;
        }
        let Some(list) = middle
            .strip_prefix(".depends_on(&[")
            .and_then(|rest| rest.strip_suffix("])"))
        else {
            return false;
        };
        list.split(", ").all(|quoted| {
            quoted
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .is_some_and(|name| {
                    !name.is_empty()
                        && name.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                        })
                })
        })
    }

    /// Contents of a stub named in the declaration.
    pub fn stub(&self, path: &str) -> &str {
        &self.stubs[path]
    }

    /// Drivers to enable for `chosen`: the chosen ones in name order, or the
    /// package's `default_driver` when none is chosen, so a package with
    /// drivers always has at least one.
    fn selected<'a>(&'a self, chosen: &[&str]) -> Vec<&'a str> {
        let mut names: Vec<&str> = self
            .install
            .drivers
            .keys()
            .map(String::as_str)
            .filter(|name| chosen.contains(name))
            .collect();
        if names.is_empty() {
            names.extend(self.install.default_driver.as_deref());
        }
        names
    }

    /// Name the config gives its default entry: that of the first chosen
    /// driver in `default_order`, else of the `default_driver` when it is
    /// among `names`, else of the first one.
    fn default_entry<'a>(&'a self, names: &[&'a str]) -> &'a str {
        let default = self.install.default_driver.as_deref();
        let main = self
            .install
            .default_order
            .iter()
            .find_map(|ordered| names.iter().find(|name| **name == ordered))
            .or_else(|| names.iter().find(|name| Some(**name) == default))
            .or(names.first());
        let Some(main) = main else {
            return "";
        };
        self.install
            .drivers
            .get(*main)
            .and_then(|driver| driver.entry.as_deref())
            .unwrap_or(*main)
    }

    /// The config file for `chosen` drivers. A config stub without `{drivers}`
    /// is copied as is. Otherwise the fragments of the selected drivers fill
    /// it, in name order.
    pub fn config_stub(&self, chosen: &[&str]) -> Option<String> {
        let config = self.install.config.as_ref()?;
        let base = self.stub(&config.stub);
        if !base.contains(DRIVERS) {
            return Some(base.to_owned());
        }
        Some(self.render_config(base, &self.selected(chosen)))
    }

    fn render_config(&self, base: &str, names: &[&str]) -> String {
        let join = |fragment: fn(&Driver) -> Option<&String>| -> String {
            names
                .iter()
                .filter_map(|name| fragment(self.install.drivers.get(*name)?))
                .map(|stub| self.stub(stub).trim_end())
                .collect::<Vec<_>>()
                .join("\n")
        };
        base.replace(DEFAULT, self.default_entry(names))
            .replace(GUARDS, &join(|driver| driver.guards.as_ref()))
            .replace(DRIVERS, &join(|driver| driver.config.as_ref()))
    }

    /// `.env.example` lines for `chosen` drivers: the package's own lines
    /// with `{default}` filled in, then those of the selected drivers.
    pub fn env_lines(&self, chosen: &[&str]) -> Vec<String> {
        let names = self.selected(chosen);
        let default = self.default_entry(&names);
        let mut lines: Vec<String> = self
            .install
            .env
            .iter()
            .map(|line| line.replace(DEFAULT, default))
            .collect();
        for name in &names {
            if let Some(driver) = self.install.drivers.get(*name) {
                lines.extend(driver.env.iter().cloned());
            }
        }
        lines
    }

    /// Keys of every `.env.example` line this package can add, whichever
    /// drivers were chosen.
    pub fn env_keys(&self) -> Vec<&str> {
        self.install
            .env
            .iter()
            .chain(self.install.drivers.values().flat_map(|driver| &driver.env))
            .map(|entry| entry.split_once('=').map_or(entry.as_str(), |(key, _)| key))
            .collect()
    }

    /// Every file `config_stub` can produce, to recognise a generated config
    /// that `remove` may delete.
    pub fn config_stubs(&self) -> Vec<String> {
        let Some(config) = &self.install.config else {
            return Vec::new();
        };
        let base = self.stub(&config.stub);
        if !base.contains(DRIVERS) {
            return vec![base.to_owned()];
        }
        let names: Vec<&str> = self.install.drivers.keys().map(String::as_str).collect();
        (1..1usize << names.len())
            .map(|mask| {
                let subset: Vec<&str> = names
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| mask & (1 << at) != 0)
                    .map(|(_, name)| *name)
                    .collect();
                self.render_config(base, &subset)
            })
            .collect()
    }

    /// Names a `use` line imports, for example `DatabaseProvider`.
    pub fn imported_names(&self) -> Vec<String> {
        let Some(provider) = &self.install.provider else {
            return Vec::new();
        };
        let path = provider
            .import
            .trim()
            .trim_start_matches("use ")
            .trim_end_matches(';');
        let last = path.rsplit("::").next().unwrap_or(path);
        last.trim_matches(|c| c == '{' || c == '}')
            .split(',')
            .map(|name| {
                let name = name.trim();
                name.rsplit(" as ").next().unwrap_or(name).trim().to_owned()
            })
            .filter(|name| !name.is_empty() && name != "self" && name != "*")
            .collect()
    }
}

/// One driver of an install package, with the rules of its package.
#[derive(Debug)]
pub struct DriverEntry<'a> {
    pub package: &'a str,
    pub name: &'a str,
    pub driver: &'a Driver,
    pub exclusive: bool,
    pub default: bool,
}

/// The resolved dependency graph of a manifest.
#[derive(Debug)]
pub struct Graph {
    /// Features of the facade, as in its Cargo.toml.
    pub features: BTreeMap<String, Vec<String>>,
    /// Connector features the CLI manages itself, each with the features it
    /// waits for (`[package.metadata.nakara]` of the facade).
    pub bridges: BTreeMap<String, Vec<String>>,
    /// Packages with an install declaration, in install order: every
    /// package comes after the present packages in its `after` list, ties
    /// broken by name.
    pub packages: Vec<Package>,
}

impl Graph {
    pub fn get(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|package| package.name == name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Packages listed after `name` in install order.
    pub fn after<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Package> + 'a {
        self.packages
            .iter()
            .skip_while(move |package| package.name != name)
            .skip(1)
    }

    pub fn profile(&self, name: &str) -> Result<(&Package, &ProfileStub)> {
        self.packages
            .iter()
            .find_map(|package| {
                package
                    .install
                    .profile
                    .as_ref()
                    .filter(|profile| profile.name == name)
                    .map(|profile| (package, profile))
            })
            .with_context(|| format!("no enabled package provides the `{name}` profile"))
    }

    /// Facade features users may name; `default` is Cargo's own.
    pub fn available(&self) -> Vec<&str> {
        self.features
            .keys()
            .map(String::as_str)
            .filter(|feature| *feature != "default")
            .collect()
    }

    /// Adds the `default_driver` features of every enabled package that has
    /// none of its drivers active, so the application compiles.
    pub fn add_default_drivers(&self, features: &mut BTreeSet<String>) {
        for package in &self.packages {
            let install = &package.install;
            let Some(default) = install
                .default_driver
                .as_ref()
                .and_then(|name| install.drivers.get(name))
            else {
                continue;
            };
            let active = install.drivers.values().any(|driver| {
                driver
                    .features
                    .iter()
                    .all(|feature| features.contains(feature))
            });
            if !active {
                features.extend(default.features.iter().cloned());
            }
        }
    }

    /// Driver choices owned by enabled install packages.
    pub fn drivers(&self) -> Vec<DriverEntry<'_>> {
        self.packages
            .iter()
            .flat_map(|package| {
                let install = &package.install;
                install
                    .drivers
                    .iter()
                    .map(move |(name, driver)| DriverEntry {
                        package: package.name.as_str(),
                        name: name.as_str(),
                        driver,
                        exclusive: install.exclusive,
                        default: install.default_driver.as_deref() == Some(name.as_str()),
                    })
            })
            .collect()
    }

    pub fn validate_feature(&self, feature: &str) -> Result<()> {
        if feature == "default" || !self.features.contains_key(feature) {
            bail!(
                "unknown Nakara feature `{feature}`; expected one of {}",
                self.available().join(", ")
            );
        }
        Ok(())
    }

    /// Packages a facade feature enables directly (`dep:<name>`).
    pub fn packages_of(&self, feature: &str) -> Vec<&str> {
        self.features
            .get(feature)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.strip_prefix("dep:"))
            .collect()
    }

    /// Enabled features that enable `feature`, such as `session` for `http`.
    pub fn dependents<'a>(
        &'a self,
        feature: &'a str,
        enabled: &'a BTreeSet<String>,
    ) -> Vec<&'a str> {
        enabled
            .iter()
            .filter(|other| {
                self.features
                    .get(*other)
                    .is_some_and(|entries| entries.iter().any(|entry| entry == feature))
            })
            .map(String::as_str)
            .collect()
    }

    /// Whether `feature` is a connector the CLI turns on and off itself.
    pub fn is_bridge(&self, feature: &str) -> bool {
        self.bridges.contains_key(feature)
    }

    /// The features a bridge connects.
    pub fn bridge_needs(&self, bridge: &str) -> Vec<&str> {
        self.bridges
            .get(bridge)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect()
    }

    /// Bridges that are off although every feature they connect is on.
    pub fn pending_bridges(&self, features: &BTreeSet<String>) -> BTreeSet<String> {
        let mut probe = features.clone();
        self.add_bridges(&mut probe, &BTreeSet::new())
            .into_iter()
            .collect()
    }

    /// Turns on every bridge whose features are all on, except those in
    /// `skip`, and returns them. A bridge can connect other bridges and
    /// enable more features, so this repeats until nothing changes.
    pub fn add_bridges(
        &self,
        features: &mut BTreeSet<String>,
        skip: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut enabled = Vec::new();
        loop {
            self.add_implied(features);
            let ready: Vec<String> = self
                .bridges
                .iter()
                .filter(|(bridge, needs)| {
                    !features.contains(*bridge)
                        && !skip.contains(*bridge)
                        && needs.iter().all(|need| features.contains(need))
                })
                .map(|(bridge, _)| bridge.clone())
                .collect();
            if ready.is_empty() {
                return enabled;
            }
            features.extend(ready.iter().cloned());
            enabled.extend(ready);
        }
    }

    /// Turns off every enabled bridge that connects a feature in `gone`, and
    /// returns them. Only bridges that lose a feature are touched, so a
    /// bridge enabled by hand for other reasons stays.
    pub fn drop_bridges(
        &self,
        features: &mut BTreeSet<String>,
        gone: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut gone = gone.clone();
        let mut dropped = Vec::new();
        loop {
            let next: Vec<String> = self
                .bridges
                .iter()
                .filter(|(bridge, needs)| {
                    features.contains(*bridge) && needs.iter().any(|need| gone.contains(need))
                })
                .map(|(bridge, _)| bridge.clone())
                .collect();
            if next.is_empty() {
                return dropped;
            }
            for bridge in next {
                features.remove(&bridge);
                gone.insert(bridge.clone());
                dropped.push(bridge);
            }
        }
    }

    /// Adds every facade feature that the selected features enable, so
    /// Cargo.toml lists the real set.
    pub fn add_implied(&self, features: &mut BTreeSet<String>) {
        let mut pending: Vec<String> = features.iter().cloned().collect();
        while let Some(feature) = pending.pop() {
            for entry in self.features.get(&feature).into_iter().flatten() {
                if self.features.contains_key(entry) && features.insert(entry.clone()) {
                    pending.push(entry.clone());
                }
            }
        }
    }
}

/// Resolves the dependencies of `manifest` (a Cargo.toml whose relative
/// paths are relative to `base`) and loads every install declaration.
pub fn resolve(manifest: &str, base: &Path) -> Result<Graph> {
    let probe = Probe::new()?;
    fs::write(probe.0.join("Cargo.toml"), probe_manifest(manifest, base)?)?;
    fs::create_dir_all(probe.0.join("src"))?;
    fs::write(probe.0.join("src/lib.rs"), "")?;
    let lock = base.join("Cargo.lock");
    if lock.is_file() {
        fs::copy(&lock, probe.0.join("Cargo.lock"))?;
    }
    let run = || -> Result<std::process::Output> {
        Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(["metadata", "--format-version", "1", "--manifest-path"])
            .arg(probe.0.join("Cargo.toml"))
            .stdin(Stdio::null())
            .output()
            .context("run cargo metadata")
    };
    let mut output = run()?;
    let probe_lock = probe.0.join("Cargo.lock");
    if !output.status.success() && probe_lock.is_file() {
        // The application's lock can pin a version that a feature it has not
        // enabled yet cannot use (`matchit` without `axum`). The probe only
        // reads declarations, so resolve again without the lock.
        fs::remove_file(&probe_lock)?;
        output = run()?;
    }
    if !output.status.success() {
        bail!(
            "cargo metadata could not resolve the project's dependencies:\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let metadata: Metadata =
        serde_json::from_slice(&output.stdout).context("parse cargo metadata output")?;
    graph(metadata)
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<MetadataPackage>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct MetadataPackage {
    id: String,
    name: String,
    manifest_path: PathBuf,
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    #[serde(default)]
    metadata: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    rename: Option<String>,
    #[serde(default)]
    optional: bool,
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Resolve {
    root: Option<String>,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    deps: Vec<NodeDependency>,
}

#[derive(Deserialize)]
struct NodeDependency {
    pkg: String,
    #[serde(default)]
    dep_kinds: Vec<DependencyKind>,
}

#[derive(Deserialize)]
struct DependencyKind {
    kind: Option<String>,
}

/// Ids of the packages the root really compiles. Cargo's resolve also
/// lists optional dependencies named only by weak features such as
/// `nakara-database?/session`; they are skipped unless a feature of their
/// dependent turns them on.
fn active(metadata: &Metadata) -> Result<BTreeSet<String>> {
    let packages: BTreeMap<&str, &MetadataPackage> = metadata
        .packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();
    let nodes: BTreeMap<&str, &Node> = metadata
        .resolve
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let root = metadata
        .resolve
        .root
        .as_deref()
        .context("cargo metadata returned no root package")?;
    let mut active = BTreeSet::from([root.to_owned()]);
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let (Some(node), Some(package)) = (nodes.get(id), packages.get(id)) else {
            continue;
        };
        let enabled = expand(&package.features, &node.features);
        for edge in &node.deps {
            let normal = edge.dep_kinds.iter().any(|kind| kind.kind.is_none());
            let Some(target) = packages.get(edge.pkg.as_str()) else {
                continue;
            };
            let declared = package
                .dependencies
                .iter()
                .find(|dependency| dependency.kind.is_none() && dependency.name == target.name);
            let on = match declared {
                Some(dependency) if dependency.optional => {
                    let key = dependency.rename.as_deref().unwrap_or(&dependency.name);
                    turned_on(&package.features, &enabled, key)
                }
                Some(_) => true,
                None => false,
            };
            if normal && on && active.insert(edge.pkg.clone()) {
                pending.push(&edge.pkg);
            }
        }
    }
    Ok(active)
}

/// `selected` plus every feature they enable.
fn expand(features: &BTreeMap<String, Vec<String>>, selected: &[String]) -> BTreeSet<String> {
    let mut enabled: BTreeSet<String> = selected.iter().cloned().collect();
    let mut pending: Vec<String> = selected.to_vec();
    while let Some(feature) = pending.pop() {
        for entry in features.get(&feature).into_iter().flatten() {
            if features.contains_key(entry) && enabled.insert(entry.clone()) {
                pending.push(entry.clone());
            }
        }
    }
    enabled
}

/// Whether the enabled features turn on optional dependency `key`: through
/// `dep:key` (Cargo lists the implicit `key = ["dep:key"]` feature too) or a
/// non-weak `key/feature`. A weak `key?/feature` does not.
fn turned_on(
    features: &BTreeMap<String, Vec<String>>,
    enabled: &BTreeSet<String>,
    key: &str,
) -> bool {
    let dep = format!("dep:{key}");
    let strong = format!("{key}/");
    enabled.iter().any(|feature| {
        features
            .get(feature)
            .into_iter()
            .flatten()
            .any(|entry| *entry == dep || entry.starts_with(&strong))
    })
}

/// Reads the connector features of the facade: `bridges` in
/// `[package.metadata.nakara]` names them, each one waits for the facade
/// features its own definition enables, and `bridge-requires` adds more.
fn read_bridges(
    metadata: Option<&serde_json::Value>,
    features: &BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<String, Vec<String>>> {
    let Some(nakara) = metadata.and_then(|metadata| metadata.get("nakara")) else {
        return Ok(BTreeMap::new());
    };
    let names: Vec<String> = match nakara.get("bridges") {
        Some(value) => serde_json::from_value(value.clone())
            .with_context(|| format!("`bridges` in `{FACADE}` must be a list of feature names"))?,
        None => return Ok(BTreeMap::new()),
    };
    let extra: BTreeMap<String, Vec<String>> = match nakara.get("bridge-requires") {
        Some(value) => serde_json::from_value(value.clone()).with_context(|| {
            format!("`bridge-requires` in `{FACADE}` must map features to feature lists")
        })?,
        None => BTreeMap::new(),
    };
    let known = |name: &str| -> Result<()> {
        if !features.contains_key(name) {
            bail!("[package.metadata.nakara]: `{name}` is not a feature of `{FACADE}`");
        }
        Ok(())
    };
    for name in extra.keys() {
        if !names.contains(name) {
            bail!("`bridge-requires` names `{name}`, which is not listed in `bridges`");
        }
    }
    let mut bridges = BTreeMap::new();
    for bridge in &names {
        known(bridge)?;
        let mut needs: Vec<String> = features[bridge]
            .iter()
            .filter(|entry| entry.as_str() != bridge && features.contains_key(*entry))
            .cloned()
            .collect();
        for name in extra.get(bridge).into_iter().flatten() {
            known(name)?;
            if !needs.contains(name) {
                needs.push(name.clone());
            }
        }
        if needs.is_empty() {
            bail!("bridge `{bridge}` does not enable any other feature of `{FACADE}`");
        }
        bridges.insert(bridge.clone(), needs);
    }
    Ok(bridges)
}

fn graph(metadata: Metadata) -> Result<Graph> {
    let active = active(&metadata)?;
    let mut features = BTreeMap::new();
    let mut bridges = BTreeMap::new();
    let mut packages = Vec::new();
    for package in metadata.packages {
        if !active.contains(&package.id) {
            continue;
        }
        if package.name == FACADE {
            features = package.features;
            bridges = read_bridges(package.metadata.as_ref(), &features)?;
        }
        let Some(install) = package
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.get("nakara"))
            .and_then(|nakara| nakara.get("install"))
        else {
            continue;
        };
        if packages
            .iter()
            .any(|other: &Package| other.name == package.name)
        {
            bail!(
                "two versions of `{}` declare Nakara install files; keep one version",
                package.name
            );
        }
        let install: Install = serde_json::from_value(install.clone()).with_context(|| {
            format!(
                "`{}` has an invalid [package.metadata.nakara.install]",
                package.name
            )
        })?;
        let directory = package
            .manifest_path
            .parent()
            .context("package manifest has no directory")?
            .join("stubs");
        let stubs = load(&package.name, &install, &directory)
            .with_context(|| format!("`{}` install declaration", package.name))?;
        packages.push(Package {
            name: package.name,
            install,
            stubs,
        });
    }
    check_conflicts(&packages)?;
    Ok(Graph {
        features,
        bridges,
        packages: order(packages)?,
    })
}

/// Validates a declaration and reads the stubs it names.
fn load(name: &str, install: &Install, directory: &Path) -> Result<BTreeMap<String, String>> {
    let mut stubs = Vec::new();
    if let Some(config) = &install.config {
        identifier(&config.name, "config name")?;
        stubs.push(&config.stub);
    }
    if let Some(provider) = &install.provider {
        line(&provider.import, "provider import")?;
        line(&provider.entry, "provider entry")?;
        if !provider.import.starts_with("use ") || !provider.import.ends_with(';') {
            bail!("provider import must be one `use ...;` line");
        }
        if !provider.entry.ends_with(',') {
            bail!("provider entry must be one expression followed by `,`");
        }
        if provider.entry.matches(DEPENDS_ON).count() > 1 {
            bail!("provider entry may contain `{DEPENDS_ON}` once");
        }
        if let Some(name) = &provider.name
            && (name.is_empty()
                || name.len() > 64
                || !name.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                }))
        {
            bail!("provider name `{name}` must be 1-64 characters of a-z, 0-9, _ or -");
        }
    }
    if let Some(module) = &install.module {
        identifier(module, "module")?;
    }
    for (driver_name, driver) in &install.drivers {
        if let Some(stub) = &driver.config {
            stubs.push(stub);
        }
        if let Some(stub) = &driver.guards {
            stubs.push(stub);
        }
        if let Some(entry) = &driver.entry
            && (entry.is_empty()
                || entry.len() > 16
                || !entry
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
        {
            bail!(
                "driver `{driver_name}`: entry `{entry}` must be 1-16 characters of a-z, 0-9 or _"
            );
        }
        if driver.guards.is_some() && install.config.is_none() {
            bail!("driver `{driver_name}` has a guards fragment but the package has no `config`");
        }
        if driver.config.is_some() && install.config.is_none() {
            bail!("driver `{driver_name}` has a config fragment but the package has no `config`");
        }
    }
    for ordered in &install.default_order {
        if !install.drivers.contains_key(ordered) {
            bail!("default_order names `{ordered}`, which is not one of the drivers");
        }
    }
    if !install.drivers.is_empty() {
        match &install.default_driver {
            Some(default) if install.drivers.contains_key(default) => {}
            Some(default) => bail!("default_driver `{default}` is not one of the drivers"),
            None => bail!(
                "a package with drivers needs a `default_driver`, so that one is always chosen"
            ),
        }
    }
    for file in &install.files {
        target(&file.path)?;
        stubs.push(&file.stub);
    }
    let driver_env = install.drivers.values().flat_map(|driver| &driver.env);
    for entry in install.env.iter().chain(driver_env) {
        line(entry, "env entry")?;
        let key = entry
            .split_once('=')
            .map(|(key, _)| key)
            .unwrap_or_default();
        if key.is_empty()
            || !key.starts_with(|c: char| c.is_ascii_uppercase())
            || !key
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            bail!("env entry `{entry}` must be KEY=value with an upper-case KEY");
        }
    }
    if let Some(profile) = &install.profile {
        if profile.name.is_empty()
            || !profile
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            bail!("profile name must contain lowercase letters, digits, or -");
        }
        stubs.push(&profile.kernel);
        stubs.extend(profile.modules.as_ref());
    }
    for after in &install.after {
        if after.is_empty() || after == name {
            bail!("`after` must name other packages");
        }
    }
    let mut contents = BTreeMap::new();
    if stubs.is_empty() {
        return Ok(contents);
    }
    let root = directory
        .canonicalize()
        .with_context(|| format!("stub directory {} not found", directory.display()))?;
    for stub in stubs {
        relative(stub, "stub")?;
        let path = directory
            .join(stub)
            .canonicalize()
            .with_context(|| format!("stub {stub} not found in {}", directory.display()))?;
        if !path.starts_with(&root) {
            bail!("stub {stub} points outside {}", directory.display());
        }
        if fs::metadata(&path)?.len() > MAX_STUB_BYTES {
            bail!("stub {stub} is larger than {MAX_STUB_BYTES} bytes");
        }
        let text =
            fs::read_to_string(&path).with_context(|| format!("read stub {}", path.display()))?;
        contents.insert(stub.clone(), text);
    }
    if install
        .drivers
        .values()
        .any(|driver| driver.config.is_some())
        && let Some(config) = &install.config
    {
        let text = &contents[&config.stub];
        let guards = install
            .drivers
            .values()
            .any(|driver| driver.guards.is_some());
        if guards && !text.contains(GUARDS) {
            bail!(
                "config stub {} must contain `{GUARDS}` because drivers have guards fragments",
                config.stub
            );
        }
        if !text.contains(DRIVERS) || !text.contains(DEFAULT) {
            bail!(
                "config stub {} must contain `{DRIVERS}` and `{DEFAULT}` because drivers have config fragments",
                config.stub
            );
        }
    }
    Ok(contents)
}

/// Two packages may not generate the same file, config, or module.
fn check_conflicts(packages: &[Package]) -> Result<()> {
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for package in packages {
        let install = &package.install;
        let mut claims = Vec::new();
        if let Some(config) = &install.config {
            claims.push(format!("src/config/{}.rs", config.name));
        }
        if let Some(module) = &install.module {
            claims.push(format!("provider `{module}`"));
        }
        claims.extend(install.files.iter().map(|file| file.path.clone()));
        if let Some(profile) = &install.profile {
            claims.push(format!("profile `{}`", profile.name));
        }
        for claim in claims {
            if let Some(owner) = owners.insert(claim.clone(), &package.name) {
                bail!("`{owner}` and `{}` both declare {claim}", package.name);
            }
        }
    }
    Ok(())
}

fn order(mut pending: Vec<Package>) -> Result<Vec<Package>> {
    // `nakara-core` installs first: its config and `.env.example` lines are the
    // application's own, ahead of every optional package.
    pending.sort_by(|a, b| {
        (a.name != "nakara-core", &a.name).cmp(&(b.name != "nakara-core", &b.name))
    });
    let present: BTreeSet<String> = pending.iter().map(|package| package.name.clone()).collect();
    let mut placed = BTreeSet::new();
    let mut ordered = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let Some(next) = pending.iter().position(|package| {
            package
                .install
                .after
                .iter()
                .all(|after| !present.contains(after) || placed.contains(after))
        }) else {
            let names: Vec<_> = pending
                .iter()
                .map(|package| package.name.as_str())
                .collect();
            bail!(
                "install `after` lists form a cycle among {}",
                names.join(", ")
            );
        };
        let package = pending.remove(next);
        placed.insert(package.name.clone());
        ordered.push(package);
    }
    Ok(ordered)
}

/// A Cargo.toml with only the dependencies of `manifest`, path
/// dependencies made absolute. `workspace = true` dependencies are skipped
/// because they resolve only inside their workspace.
fn probe_manifest(manifest: &str, base: &Path) -> Result<String> {
    let document: DocumentMut = manifest.parse().context("parse Cargo.toml")?;
    let mut probe: DocumentMut = "[package]\nname = \"nakara-probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n"
        .parse()?;
    let mut dependencies = toml_edit::Table::new();
    if let Some(table) = document.get("dependencies").and_then(Item::as_table_like) {
        for (name, item) in table.iter() {
            let mut item = item.clone();
            if let Some(table) = item.as_table_like_mut() {
                if table.get("workspace").is_some() {
                    continue;
                }
                if let Some(path) = table.get("path").and_then(Item::as_str) {
                    let path = base.join(path);
                    table.insert("path", toml_edit::value(path.to_string_lossy().as_ref()));
                }
            }
            dependencies.insert(name, item);
        }
    }
    probe["dependencies"] = Item::Table(dependencies);
    Ok(probe.to_string())
}

/// A temporary directory removed on drop.
struct Probe(PathBuf);

impl Probe {
    fn new() -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "nakara-probe-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory)?;
        Ok(Self(directory))
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn identifier(name: &str, what: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit() || c == '_')
        || [
            "mod",
            "self",
            "super",
            "crate",
            "config",
            "kernel",
            "modules",
            "providers",
        ]
        .contains(&name)
    {
        bail!("{what} `{name}` must be a snake_case Rust identifier");
    }
    Ok(())
}

fn line(text: &str, what: &str) -> Result<()> {
    if text.trim().is_empty() || text.contains(['\n', '\r']) || has_marker(text) {
        bail!("{what} must be one non-empty line without `nakara:` markers");
    }
    Ok(())
}

/// Whether `text` contains a marker such as `nakara:items:end`, as opposed
/// to a path such as `nakara::database`.
fn has_marker(text: &str) -> bool {
    text.match_indices("nakara:").any(|(at, found)| {
        let rest = &text[at + found.len()..];
        !rest.starts_with(':') && !text[..at].ends_with(':')
    })
}

fn relative(path: &str, what: &str) -> Result<()> {
    let path = Path::new(path);
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        bail!(
            "{what} path `{}` must be relative without `..`",
            path.display()
        );
    }
    Ok(())
}

fn target(path: &str) -> Result<()> {
    relative(path, "file")?;
    if !path.starts_with("src/") || !path.ends_with(".rs") || SKELETON.contains(&path) {
        bail!("file `{path}` must be a new .rs file under src/");
    }
    Ok(())
}
#[cfg(test)]
#[path = "../../tests/unit/project/packages.rs"]
mod tests;
