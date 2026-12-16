//! Pending file changes of one CLI command. Nothing touches the disk
//! until `commit`, so a command that fails a check leaves the project as
//! it was, and `--dry-run` can list exactly what would change.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

/// Where `Changes::insert` puts a line.
pub enum Order<'a> {
    /// Alphabetically among the lines just above the marker, as rustfmt
    /// sorts `mod` and `use` declarations.
    Sorted,
    /// Above the first of these lines that is present, else above the
    /// marker, so provider and config entries keep install order.
    Before(&'a [String]),
}

/// Pending file changes, keyed by path relative to the project root.
/// `None` deletes the file.
pub struct Changes {
    root: PathBuf,
    files: BTreeMap<String, Option<String>>,
    pub notes: Vec<String>,
}

impl Changes {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            files: BTreeMap::new(),
            notes: Vec::new(),
        }
    }

    /// The pending contents of `path`, else its contents on disk.
    pub fn read(&self, path: &str) -> Result<Option<String>> {
        if let Some(pending) = self.files.get(path) {
            return Ok(pending.clone());
        }
        let full = self.root.join(path);
        if !full.is_file() {
            return Ok(None);
        }
        fs::read_to_string(&full)
            .map(Some)
            .with_context(|| format!("read {}", full.display()))
    }

    pub fn write(&mut self, path: &str, contents: String) {
        self.files.insert(path.to_owned(), Some(contents));
    }

    /// Deletes `path` if it still equals `template`, the stub it came from;
    /// otherwise keeps it and adds a note.
    pub fn delete_generated(&mut self, path: &str, template: &str) -> Result<()> {
        self.delete_generated_any(path, &[template.to_owned()])
    }

    /// Like `delete_generated`, for a file that can come from several
    /// stubs, such as a config rendered for the chosen drivers.
    pub fn delete_generated_any(&mut self, path: &str, templates: &[String]) -> Result<()> {
        match self.read(path)? {
            Some(contents) if templates.contains(&contents) => {
                self.files.insert(path.to_owned(), None);
            }
            Some(_) => self.notes.push(format!(
                "kept {path} because it was edited; it is no longer compiled, delete it when you no longer need it"
            )),
            None => {}
        }
        Ok(())
    }

    /// Inserts `line` into `path` above `marker`, at the place `order`
    /// gives. Does nothing when the line is already present.
    pub fn insert(&mut self, path: &str, marker: &str, line: &str, order: Order<'_>) -> Result<()> {
        let contents = self
            .read(path)?
            .with_context(|| format!("{path} not found"))?;
        let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
        if lines.iter().any(|existing| existing.trim() == line) {
            return Ok(());
        }
        let Some(marker_at) = lines.iter().position(|existing| existing.trim() == marker) else {
            bail!("{path} has no `{marker}` marker; add `{line}` by hand or restore the marker");
        };
        let at = match order {
            Order::Before(later) => lines[..marker_at]
                .iter()
                .position(|existing| later.iter().any(|other| existing.trim() == other))
                .unwrap_or(marker_at),
            Order::Sorted => {
                let start = lines[..marker_at]
                    .iter()
                    .rposition(|existing| {
                        let existing = existing.trim();
                        existing.is_empty() || existing.starts_with("//")
                    })
                    .map_or(0, |blank| blank + 1);
                (start..marker_at)
                    .find(|&index| lines[index].trim() > line)
                    .unwrap_or(marker_at)
            }
        };
        let indent: String = lines[marker_at]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        lines.insert(at, format!("{indent}{line}"));
        self.write(path, lines.join("\n") + "\n");
        Ok(())
    }

    /// Replaces the line of `path` whose trimmed text is `old` with `new`,
    /// keeping its indentation.
    pub fn replace(&mut self, path: &str, old: &str, new: &str) -> Result<()> {
        let contents = self
            .read(path)?
            .with_context(|| format!("{path} not found"))?;
        let lines: Vec<String> = contents
            .lines()
            .map(|line| {
                if line.trim() == old {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    format!("{indent}{new}")
                } else {
                    line.to_owned()
                }
            })
            .collect();
        self.write(path, lines.join("\n") + "\n");
        Ok(())
    }

    /// Rust files under `src/` that will still exist and contain `needle`,
    /// except those starting with one of `skipped`.
    pub fn sources_using(&self, needle: &str, skipped: &[String]) -> Result<Vec<String>> {
        let mut found = Vec::new();
        let mut pending = vec![self.root.join("src")];
        while let Some(directory) = pending.pop() {
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries {
                let path = entry?.path();
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                if path.extension().is_none_or(|extension| extension != "rs") {
                    continue;
                }
                let relative = path
                    .strip_prefix(&self.root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if skipped
                    .iter()
                    .any(|prefix| relative.starts_with(prefix.as_str()))
                {
                    continue;
                }
                if self
                    .read(&relative)?
                    .is_some_and(|contents| contents.contains(needle))
                {
                    found.push(relative);
                }
            }
        }
        found.sort();
        Ok(found)
    }

    pub fn describe(&self) -> Vec<String> {
        self.files
            .iter()
            .filter_map(|(path, contents)| {
                let current = self.root.join(path);
                match contents {
                    None => Some(format!("delete {path}")),
                    Some(contents) if !current.exists() => Some(format!("create {path}")),
                    Some(contents)
                        if fs::read_to_string(&current).ok().as_ref() != Some(contents) =>
                    {
                        Some(format!("update {path}"))
                    }
                    Some(_) => None,
                }
            })
            .collect()
    }

    /// Writes every pending file, Cargo.toml last, then removes directories
    /// left empty by deleted files.
    pub fn commit(self) -> Result<()> {
        let manifest = "Cargo.toml";
        let ordered = self
            .files
            .iter()
            .filter(|(path, _)| path.as_str() != manifest)
            .chain(self.files.get_key_value(manifest));
        for (path, contents) in ordered {
            let full = self.root.join(path);
            match contents {
                Some(contents) => {
                    if let Some(parent) = full.parent() {
                        fs::create_dir_all(parent)
                            .with_context(|| format!("create {}", parent.display()))?;
                    }
                    fs::write(&full, contents)
                        .with_context(|| format!("write {}", full.display()))?;
                }
                None => {
                    fs::remove_file(&full).with_context(|| format!("delete {}", full.display()))?;
                    let source = self.root.join("src");
                    let mut parent = full.parent();
                    while let Some(directory) = parent {
                        if directory == source || fs::remove_dir(directory).is_err() {
                            break;
                        }
                        parent = directory.parent();
                    }
                }
            }
        }
        Ok(())
    }
}

/// Removes lines whose trimmed text equals one of `targets`.
pub fn remove_lines(contents: &str, targets: &[&str]) -> String {
    contents
        .lines()
        .filter(|line| !targets.contains(&line.trim()))
        .map(|line| format!("{line}\n"))
        .collect()
}
