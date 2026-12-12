//! Offline plugin metadata and `ServiceLoader` manifest maintenance.
//! Runtime class initialization, constructors and Versioned.version are not run.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    config,
    error::{Error, Result},
    output::{self, OutputFormat},
};

#[path = "connect_plugin_archive.rs"]
mod archive;

const TYPES: &[(&str, &str)] = &[
    ("org.apache.kafka.connect.source.SourceConnector", "source"),
    ("org.apache.kafka.connect.sink.SinkConnector", "sink"),
    ("org.apache.kafka.connect.storage.Converter", "converter"),
    (
        "org.apache.kafka.connect.storage.HeaderConverter",
        "header_converter",
    ),
    (
        "org.apache.kafka.connect.transforms.Transformation",
        "transformation",
    ),
    (
        "org.apache.kafka.connect.transforms.predicates.Predicate",
        "predicate",
    ),
    (
        "org.apache.kafka.common.config.provider.ConfigProvider",
        "configprovider",
    ),
    (
        "org.apache.kafka.connect.rest.ConnectRestExtension",
        "rest_extension",
    ),
    (
        "org.apache.kafka.connect.connector.policy.ConnectorClientConfigOverridePolicy",
        "connector_client_config_override_policy",
    ),
];
const SERVICE: &str = "META-INF/services/";
const MAX_FILE: u64 = 256 * 1024 * 1024;

/// Native static plugin-path operations, without executing plugin code.
#[derive(Debug, Clone, clap::Args)]
pub struct Args {
    /// Explicitly select static metadata semantics; JVM loadability/version are unverified.
    #[arg(long, global = true)]
    pub metadata_only: bool,
    /// Operation on plugin metadata.
    #[command(subcommand)]
    pub action: Action,
}

/// Offline counterparts of the original tool's operations.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum Action {
    /// Inspect class hierarchy and service declarations; runtime loadability is unknown.
    List(Providers),
    /// Synchronize statically proven providers; does not claim JVM loadability.
    SyncManifests {
        /// Plugin providers.
        #[command(flatten)]
        providers: Providers,
        /// Compute changes without writing.
        #[arg(long)]
        dry_run: bool,
        /// Retain service declarations whose class file is absent.
        #[arg(long)]
        keep_not_found: bool,
    },
}

/// Same provider selection options as Kafka's tool.
#[derive(Debug, Clone, clap::Args)]
pub struct Providers {
    /// A plugin location, JAR/ZIP or class directory (repeatable).
    #[arg(long)]
    plugin_location: Vec<PathBuf>,
    /// Comma-separated directories containing plugin locations (repeatable).
    #[arg(long)]
    plugin_path: Vec<String>,
    /// Worker properties supplying plugin.path (repeatable).
    #[arg(long)]
    worker_config: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct Class {
    parents: Vec<String>,
    concrete: bool,
    public_constructor: bool,
}

fn bad(message: &str) -> Error {
    Error::Usage(format!("invalid plugin metadata: {message}"))
}

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(length)
            .ok_or_else(|| bad("length overflow"))?;
        let value = self
            .data
            .get(self.at..end)
            .ok_or_else(|| bad("truncated class"))?;
        self.at = end;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(
            self.take(2)?.try_into().map_err(|_| bad("u16"))?,
        ))
    }
    fn int(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().map_err(|_| bad("u32"))?,
        ))
    }
}

fn class(data: &[u8]) -> Result<(String, Class)> {
    let mut input = Cursor { data, at: 0 };
    if input.int()? != 0xcafe_babe {
        return Err(bad("class magic"));
    }
    input.take(4)?;
    let count = usize::from(input.short()?);
    let mut utf = BTreeMap::new();
    let mut classes = BTreeMap::new();
    let mut index = 1;
    while index < count {
        match input.byte()? {
            1 => {
                let length = usize::from(input.short()?);
                // Java identifiers/descriptors needed here use ordinary UTF-8;
                // unrelated modified-UTF8 constants must not invalidate a class.
                utf.insert(
                    index,
                    String::from_utf8_lossy(input.take(length)?).into_owned(),
                );
            }
            7 => {
                classes.insert(index, usize::from(input.short()?));
            }
            3 | 4 | 9..=12 | 17 | 18 => {
                input.take(4)?;
            }
            5 | 6 => {
                input.take(8)?;
                index += 1;
            }
            8 | 16 | 19 | 20 => {
                input.take(2)?;
            }
            15 => {
                input.take(3)?;
            }
            _ => return Err(bad("constant pool tag")),
        }
        index += 1;
    }
    let name = |id: u16| -> Result<String> {
        let string = classes
            .get(&usize::from(id))
            .and_then(|key| utf.get(key))
            .ok_or_else(|| bad("class name reference"))?;
        Ok(string.replace('/', "."))
    };
    let flags = input.short()?;
    let own = name(input.short()?)?;
    let parent = input.short()?;
    let mut parents = Vec::new();
    if parent != 0 {
        parents.push(name(parent)?);
    }
    for _ in 0..input.short()? {
        parents.push(name(input.short()?)?);
    }
    let attributes = |cursor: &mut Cursor<'_>| -> Result<()> {
        for _ in 0..cursor.short()? {
            cursor.short()?;
            let length = usize::try_from(cursor.int()?).map_err(|_| bad("attribute length"))?;
            cursor.take(length)?;
        }
        Ok(())
    };
    for _ in 0..input.short()? {
        input.take(6)?;
        attributes(&mut input)?;
    }
    let mut public_constructor = false;
    for _ in 0..input.short()? {
        let access = input.short()?;
        let method = input.short()?;
        let signature = input.short()?;
        public_constructor |= access & 1 != 0
            && utf
                .get(&usize::from(method))
                .is_some_and(|value| value == "<init>")
            && utf
                .get(&usize::from(signature))
                .is_some_and(|value| value == "()V");
        attributes(&mut input)?;
    }
    attributes(&mut input)?;
    if input.at != data.len() {
        return Err(bad("class trailing data"));
    }
    Ok((
        own,
        Class {
            parents,
            concrete: flags & 0x601 == 1,
            public_constructor,
        },
    ))
}

fn archive_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|value| value.eq_ignore_ascii_case("jar") || value.eq_ignore_ascii_case("zip"))
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    if fs::metadata(path)?.len() > MAX_FILE {
        return Err(bad("file exceeds 256 MiB"));
    }
    Ok(fs::read(path)?)
}

fn locations(providers: &Providers) -> Result<Vec<PathBuf>> {
    if providers.plugin_location.is_empty()
        && providers.plugin_path.is_empty()
        && providers.worker_config.is_empty()
    {
        return Err(bad(
            "specify --plugin-location, --plugin-path or --worker-config",
        ));
    }
    let mut paths = providers.plugin_path.clone();
    for file in &providers.worker_config {
        if let Some(value) = config::load_properties(file)?.get("plugin.path") {
            paths.push(value.clone());
        }
    }
    let mut found = BTreeSet::new();
    for list in paths {
        for element in list.split(',') {
            if element.trim().is_empty() {
                return Err(bad("empty plugin.path element"));
            }
            let path = fs::canonicalize(element.trim())?;
            if path.is_dir() {
                for entry in fs::read_dir(path)? {
                    let entry = entry?.path();
                    if entry.is_dir() || archive_path(&entry) {
                        found.insert(fs::canonicalize(entry)?);
                    }
                }
            } else if archive_path(&path) {
                found.insert(path);
            }
        }
    }
    for path in &providers.plugin_location {
        found.insert(fs::canonicalize(path)?);
    }
    Ok(found.into_iter().collect())
}

fn directory_files(
    path: &Path,
    visited: &mut BTreeSet<PathBuf>,
    files: &mut Vec<PathBuf>,
    depth: usize,
) -> Result<()> {
    if depth >= 128 {
        return Err(bad("directory nesting limit"));
    }
    if !visited.insert(fs::canonicalize(path)?) {
        return Ok(());
    }
    if visited.len() > 100_000 {
        return Err(bad("directory traversal limit"));
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?.path();
        if entry.is_dir() {
            directory_files(&entry, visited, files, depth + 1)?;
        } else if archive_path(&entry) || entry.extension().is_some_and(|ext| ext == "class") {
            files.push(entry);
        }
    }
    Ok(())
}

struct Location {
    path: PathBuf,
    jars: BTreeMap<PathBuf, BTreeMap<String, Vec<u8>>>,
    classes: BTreeMap<String, Class>,
    manifests: BTreeMap<String, BTreeSet<String>>,
    loose: bool,
}

fn service(value: &[u8]) -> Result<BTreeSet<String>> {
    let text = std::str::from_utf8(value).map_err(|_| bad("service manifest UTF-8"))?;
    let mut result = BTreeSet::new();
    for line in text.lines() {
        let name = line.split('#').next().unwrap_or_default().trim();
        if name.is_empty() {
            continue;
        }
        if name.split('.').any(|part| {
            part.is_empty()
                || !part
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '$'))
        }) {
            return Err(bad("service provider class name"));
        }
        result.insert(name.into());
    }
    Ok(result)
}

impl Location {
    fn read(path: PathBuf) -> Result<Self> {
        let mut files = Vec::new();
        if path.is_dir() {
            directory_files(&path, &mut BTreeSet::new(), &mut files, 0)?;
        } else if archive_path(&path) {
            files.push(path.clone());
        } else {
            return Err(bad("location must be a directory or JAR/ZIP"));
        }
        files.sort();
        let has_jars = files.iter().any(|file| archive_path(file));
        let mut location = Self {
            path,
            jars: BTreeMap::new(),
            classes: BTreeMap::new(),
            manifests: BTreeMap::new(),
            loose: !has_jars,
        };
        for file in files {
            if archive_path(&file) {
                let entries = archive::read(&read_file(&file)?)?;
                for (name, value) in &entries {
                    location.add(name, value)?;
                }
                location.jars.insert(file, entries);
            } else if !has_jars {
                let (name, metadata) = class(&read_file(&file)?)?;
                location.insert_class(name, metadata)?;
            }
        }
        if location.loose {
            for (kind, _) in TYPES {
                let manifest = location.path.join(format!("{SERVICE}{kind}"));
                if manifest.is_file() {
                    location
                        .manifests
                        .insert((*kind).into(), service(&read_file(&manifest)?)?);
                }
            }
        }
        Ok(location)
    }
    fn insert_class(&mut self, name: String, metadata: Class) -> Result<()> {
        if self.classes.insert(name, metadata).is_some() {
            return Err(bad(
                "duplicate class in plugin location; classloader precedence requires JVM resolution",
            ));
        }
        Ok(())
    }
    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "JVM resource class suffix is case sensitive"
    )]
    fn add(&mut self, name: &str, value: &[u8]) -> Result<()> {
        if name.ends_with(".class") && !name.starts_with("META-INF/") && name != "module-info.class"
        {
            let (class_name, metadata) = class(value)?;
            if format!("{}.class", class_name.replace('.', "/")) != name {
                return Err(bad("class internal name does not match JAR entry"));
            }
            self.insert_class(class_name, metadata)?;
        }
        match name.strip_prefix(SERVICE) {
            Some(kind) if TYPES.iter().any(|(key, _)| *key == kind) => {
                self.manifests
                    .entry(kind.into())
                    .or_default()
                    .extend(service(value)?);
            }
            _ => {}
        }
        Ok(())
    }
    fn inherits(&self, name: &str, target: &str, seen: &mut BTreeSet<String>) -> bool {
        if name == target {
            return true;
        }
        if seen.len() >= 128 || !seen.insert(name.into()) {
            return false;
        }
        self.classes.get(name).is_some_and(|metadata| {
            metadata
                .parents
                .iter()
                .any(|parent| self.inherits(parent, target, seen))
        })
    }
}

#[derive(Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent metadata/output facts, not a state machine"
)]
struct Row {
    plugin_name: String,
    plugin_type: String,
    plugin_location: String,
    class_present: bool,
    static_candidate: bool,
    has_manifest: bool,
    manifest_after: bool,
    dry_run: bool,
    runtime_loadable: Option<bool>,
    plugin_version: Option<String>,
    metadata_mode: &'static str,
}

fn rows(location: &Location) -> Vec<Row> {
    let mut result = Vec::new();
    for (kind, label) in TYPES {
        let mut names = location.manifests.get(*kind).cloned().unwrap_or_default();
        for (name, metadata) in &location.classes {
            if metadata.concrete && location.inherits(name, kind, &mut BTreeSet::new()) {
                names.insert(name.clone());
            }
        }
        for name in names {
            let candidate = location
                .classes
                .get(&name)
                .is_some_and(|metadata| metadata.concrete && metadata.public_constructor)
                && location.inherits(&name, kind, &mut BTreeSet::new());
            result.push(Row {
                class_present: location.classes.contains_key(&name),
                static_candidate: candidate,
                has_manifest: location
                    .manifests
                    .get(*kind)
                    .is_some_and(|values| values.contains(&name)),
                manifest_after: location
                    .manifests
                    .get(*kind)
                    .is_some_and(|values| values.contains(&name)),
                dry_run: false,
                plugin_name: name,
                plugin_type: (*label).into(),
                plugin_location: location.path.display().to_string(),
                runtime_loadable: None,
                plugin_version: None,
                metadata_mode: "static-no-jvm",
            });
        }
    }
    result
}

/// Execute offline metadata inspection or manifest synchronization.
pub fn execute(args: &Args, format: OutputFormat) -> Result<()> {
    if !args.metadata_only {
        return Err(Error::Unsupported("full plugin scanning executes Java constructors and Versioned.version(); select --metadata-only for native static inspection and manifest maintenance".into()));
    }
    let (providers, sync) = match &args.action {
        Action::List(providers) => (providers, None),
        Action::SyncManifests {
            providers,
            dry_run,
            keep_not_found,
        } => (providers, Some((*dry_run, *keep_not_found))),
    };
    let locations = locations(providers)?
        .into_iter()
        .map(Location::read)
        .collect::<Result<Vec<_>>>()?;
    let mut result = Vec::new();
    // Validate every location before any write.
    for location in &locations {
        result.extend(rows(location));
    }
    if let Some((dry_run, keep)) = sync {
        let plans = locations
            .iter()
            .map(|location| synchronize(location, keep))
            .collect::<Result<Vec<_>>>()?;
        for row in &mut result {
            row.manifest_after =
                row.static_candidate || (row.has_manifest && (row.class_present || keep));
            row.dry_run = dry_run;
        }
        if !dry_run {
            for plan in plans.into_iter().flatten() {
                if let Some(bytes) = plan.bytes {
                    fs::create_dir_all(plan.path.parent().ok_or_else(|| bad("manifest parent"))?)?;
                    atomic_write(&plan.path, &bytes)?;
                } else if plan.path.exists() {
                    fs::remove_file(plan.path)?;
                }
            }
        }
    }
    output::write_value(format, "connect-plugin-path", &result, |values| {
        let mut table = comfy_table::Table::new();
        table.set_header([
            "Plugin",
            "Type",
            "Class present",
            "Static candidate",
            "Manifest",
            "Manifest after",
            "Dry run",
            "Runtime loadable",
            "Location",
        ]);
        for row in values {
            table.add_row([
                row.plugin_name.clone(),
                row.plugin_type.clone(),
                row.class_present.to_string(),
                row.static_candidate.to_string(),
                row.has_manifest.to_string(),
                row.manifest_after.to_string(),
                row.dry_run.to_string(),
                "UNKNOWN (static metadata)".into(),
                row.plugin_location.clone(),
            ]);
        }
        table.to_string()
    })
}

struct WritePlan {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
}

fn synchronize(location: &Location, keep: bool) -> Result<Vec<WritePlan>> {
    let mut desired = location.manifests.clone();
    for row in rows(location) {
        let kind = TYPES
            .iter()
            .find(|(_, label)| *label == row.plugin_type)
            .ok_or_else(|| bad("plugin type"))?
            .0;
        if row.static_candidate {
            desired
                .entry(kind.into())
                .or_default()
                .insert(row.plugin_name);
        }
    }
    if !keep {
        for names in desired.values_mut() {
            names.retain(|name| location.classes.contains_key(name));
        }
    }
    if desired == location.manifests {
        return Ok(Vec::new());
    }
    let mut plans = Vec::new();
    if location.loose {
        for (kind, names) in desired {
            let target = location.path.join(format!("{SERVICE}{kind}"));
            plans.push(WritePlan {
                path: target,
                bytes: (!names.is_empty()).then(|| manifest(&names).into_bytes()),
            });
        }
    } else {
        let single = location.path.is_file();
        let shim = location.path.join("connect-plugin-path-shim-1.0.0.jar");
        let mut jars = location.jars.clone();
        if !single {
            jars.entry(shim.clone()).or_default();
        }
        for (path, mut entries) in jars {
            let before = entries.clone();
            for (kind, names) in &desired {
                let key = format!("{SERVICE}{kind}");
                let old = entries
                    .get(&key)
                    .map(|bytes| service(bytes))
                    .transpose()?
                    .unwrap_or_default();
                let mut after: BTreeSet<_> = old.intersection(names).cloned().collect();
                if single || path == shim {
                    after.extend(
                        names
                            .difference(&location.manifests.get(kind).cloned().unwrap_or_default())
                            .cloned(),
                    );
                }
                if after != old {
                    if after.is_empty() {
                        entries.remove(&key);
                    } else {
                        entries.insert(key, manifest(&after).into_bytes());
                    }
                }
            }
            if entries == before {
                continue;
            }
            if before.keys().any(|name| {
                name.to_ascii_uppercase().starts_with("META-INF/")
                    && [".SF", ".RSA", ".DSA", ".EC"]
                        .iter()
                        .any(|suffix| name.to_ascii_uppercase().ends_with(suffix))
            }) {
                return Err(Error::Unsupported("refusing to invalidate signed plugin JAR; use an unsigned copy or class directory".into()));
            }
            plans.push(WritePlan {
                path,
                bytes: if entries.is_empty() {
                    None
                } else {
                    Some(archive::write(&entries)?)
                },
            });
        }
    }
    Ok(plans)
}

fn manifest(names: &BTreeSet<String>) -> String {
    format!(
        "# Generated by native connect-plugin-path (static metadata; runtime loadability unverified)\n{}\n",
        names.iter().cloned().collect::<Vec<_>>().join("\n")
    )
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| bad("output parent"))?;
    let temporary_path = parent.join(format!(".connect-plugin-path-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut temporary = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)?;
        temporary.write_all(bytes)?;
        if path.exists() {
            temporary.set_permissions(fs::metadata(path)?.permissions())?;
        }
        temporary.sync_all()?;
        drop(temporary);
        fs::rename(&temporary_path, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_class_and_manifest_are_errors() {
        for length in 0..64 {
            assert!(class(&vec![0; length]).is_err());
        }
        assert_eq!(
            service(b" # ignored\nexample.Plugin # comment\nexample.Plugin\n").unwrap(),
            BTreeSet::from(["example.Plugin".into()])
        );
        assert!(service(b"../bad").is_err());
    }

    #[test]
    fn inheritance_handles_cycles_and_missing_dependency() {
        let location = Location {
            path: PathBuf::new(),
            jars: BTreeMap::new(),
            manifests: BTreeMap::new(),
            loose: true,
            classes: BTreeMap::from([
                (
                    "A".into(),
                    Class {
                        parents: vec!["B".into()],
                        concrete: true,
                        public_constructor: true,
                    },
                ),
                (
                    "B".into(),
                    Class {
                        parents: vec!["A".into(), TYPES[0].0.into()],
                        concrete: false,
                        public_constructor: false,
                    },
                ),
            ]),
        };
        assert!(location.inherits("A", TYPES[0].0, &mut BTreeSet::new()));
        assert!(!location.inherits("A", TYPES[1].0, &mut BTreeSet::new()));
        assert!(!location.inherits("missing", TYPES[0].0, &mut BTreeSet::new()));
    }
}
