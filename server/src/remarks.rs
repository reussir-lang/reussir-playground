//! Rene command-plan parsing and token-reuse report normalization.
//!
//! `rrc` deliberately preserves MLIR's nested location graph. The browser
//! does not need to understand filesystem paths or location-table indexes, so
//! this module resolves every file leaf and maps it onto the playground's
//! three read-only source identities: `main.rr`, `core/src/**`, and
//! `std/src/**`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

const REPORT_SCHEMA: &str = "reussir.token-reuse.v1";
const MAX_REPORT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct ReneInspect {
    pub plan: RenePlan,
}

#[derive(Debug, Deserialize)]
pub struct RenePlan {
    pub nodes: Vec<ReneNode>,
}

#[derive(Debug, Deserialize)]
pub struct ReneNode {
    pub package: String,
    pub dir: PathBuf,
    pub commands: Vec<ReneCommand>,
}

#[derive(Debug, Deserialize)]
pub struct ReneCommand {
    #[serde(default)]
    pub target: Option<String>,
    pub emit: String,
    pub argv: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourcePosition {
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceSpan {
    pub path: String,
    pub start: SourcePosition,
    pub end: SourcePosition,
}

#[derive(Clone, Debug, Serialize)]
pub struct TokenReuseAnnotation {
    pub id: String,
    pub package: String,
    pub kind: String,
    pub sources: Vec<SourceSpan>,
    pub sinks: Vec<SourceSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
    pub available_tokens: u64,
    pub compatible_tokens: u64,
    pub instances: Vec<String>,
    pub occurrences: u64,
}

impl ReneInspect {
    /// Reuse Rene's authoritative root command for an editor-only emission.
    /// Linking and token-report outputs are removed; package interfaces,
    /// source roots, target/profile flags, and PolyFFI paths remain exactly as
    /// Rene resolved them.
    pub fn text_command(
        &self,
        root_package: &str,
        emit: &str,
        output: &Path,
    ) -> Result<Vec<OsString>> {
        let node = self
            .plan
            .nodes
            .iter()
            .find(|node| node.package == root_package)
            .context("Rene plan has no root package")?;
        let command = node
            .commands
            .iter()
            .find(|command| command.target.as_deref() == Some(root_package))
            .or_else(|| {
                node.commands
                    .iter()
                    .find(|command| command.emit == "staticlib" || command.emit == "executable")
            })
            .context("Rene plan has no root artifact command")?;
        anyhow::ensure!(
            command.argv.first().map(String::as_str) == Some("rrc"),
            "Rene plan root command does not start with rrc"
        );

        let mut args = Vec::with_capacity(command.argv.len());
        let mut index = 1;
        while index < command.argv.len() {
            let arg = &command.argv[index];
            match arg.as_str() {
                "--emit" => {
                    anyhow::ensure!(index + 1 < command.argv.len(), "missing --emit value");
                    args.push(OsString::from("--emit"));
                    args.push(OsString::from(emit));
                    index += 2;
                }
                "-o" => {
                    anyhow::ensure!(index + 1 < command.argv.len(), "missing -o value");
                    args.push(OsString::from("-o"));
                    args.push(output.as_os_str().to_owned());
                    index += 2;
                }
                "--token-reuse-remarks" => {
                    anyhow::ensure!(
                        index + 1 < command.argv.len(),
                        "missing --token-reuse-remarks value"
                    );
                    index += 2;
                }
                _ => {
                    args.push(OsString::from(arg));
                    index += 1;
                }
            }
        }
        Ok(args)
    }

    pub fn load_annotations(
        &self,
        root_package: &str,
        build_dir: &Path,
    ) -> Result<Vec<TokenReuseAnnotation>> {
        let roots = SourceRoots::from_plan(&self.plan, root_package);
        let mut annotations = Vec::new();
        let mut report_number = 0usize;

        for node in &self.plan.nodes {
            for command in &node.commands {
                let Some(report_path) = option_value(&command.argv, "--token-reuse-remarks") else {
                    continue;
                };
                report_number += 1;
                let report_path = PathBuf::from(report_path);
                ensure_inside_existing(&report_path, build_dir).with_context(|| {
                    format!(
                        "Rene planned an unsafe token-reuse report path: {}",
                        report_path.display()
                    )
                })?;
                let metadata = std::fs::metadata(&report_path)
                    .with_context(|| format!("cannot inspect {}", report_path.display()))?;
                anyhow::ensure!(
                    metadata.len() <= MAX_REPORT_BYTES,
                    "token-reuse report is larger than {MAX_REPORT_BYTES} bytes: {}",
                    report_path.display()
                );
                let bytes = std::fs::read(&report_path)
                    .with_context(|| format!("cannot read {}", report_path.display()))?;
                let report: RawReport = serde_json::from_slice(&bytes)
                    .with_context(|| format!("invalid report {}", report_path.display()))?;
                report.validate()?;
                annotations.extend(report.normalize(
                    &roots,
                    &node.package,
                    root_package,
                    report_number,
                ));
            }
        }
        Ok(annotations)
    }
}

fn option_value<'a>(argv: &'a [String], option: &str) -> Option<&'a str> {
    argv.windows(2)
        .find(|pair| pair[0] == option)
        .map(|pair| pair[1].as_str())
}

#[derive(Debug, Deserialize)]
struct RawReport {
    schema: String,
    coordinates: Coordinates,
    files: Vec<String>,
    locations: Vec<RawLocation>,
    decisions: Vec<RawDecision>,
}

#[derive(Debug, Deserialize)]
struct Coordinates {
    line_base: u8,
    column_base: u8,
    column_unit: String,
    end: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RawLocation {
    File {
        file: usize,
        start: SourcePosition,
        end: SourcePosition,
    },
    Name {
        child: usize,
    },
    Callsite {
        callee: usize,
        caller: usize,
    },
    Fused {
        locations: Vec<usize>,
    },
    Unknown,
    Opaque,
}

#[derive(Debug, Deserialize)]
struct RawDecision {
    kind: String,
    sink: usize,
    #[serde(default)]
    source: Option<usize>,
    #[serde(default)]
    strategy: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    score: Option<i64>,
    available_tokens: u64,
    compatible_tokens: u64,
    #[serde(default)]
    instances: Vec<String>,
    #[serde(default = "one")]
    occurrences: u64,
}

fn one() -> u64 {
    1
}

impl RawReport {
    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.schema == REPORT_SCHEMA,
            "unsupported report schema: {}",
            self.schema
        );
        anyhow::ensure!(
            self.coordinates.line_base == 1
                && self.coordinates.column_base == 1
                && self.coordinates.column_unit == "utf-8-byte"
                && self.coordinates.end == "exclusive",
            "unsupported token-reuse coordinate system"
        );
        Ok(())
    }

    fn normalize(
        &self,
        roots: &SourceRoots,
        report_package: &str,
        root_package: &str,
        report_number: usize,
    ) -> Vec<TokenReuseAnnotation> {
        self.decisions
            .iter()
            .enumerate()
            .filter_map(|(decision_number, decision)| {
                let sinks = self.resolve(decision.sink, roots, report_package);
                if sinks.is_empty() {
                    return None;
                }
                let sources = decision
                    .source
                    .map(|location| self.resolve(location, roots, report_package))
                    .unwrap_or_default();
                let display_package = if report_package == root_package {
                    "main"
                } else {
                    report_package
                };
                Some(TokenReuseAnnotation {
                    id: format!("{display_package}:{report_number}:{decision_number}"),
                    package: display_package.to_owned(),
                    kind: decision.kind.clone(),
                    sources,
                    sinks,
                    strategy: decision.strategy.clone(),
                    reason: decision.reason.clone(),
                    score: decision.score,
                    available_tokens: decision.available_tokens,
                    compatible_tokens: decision.compatible_tokens,
                    instances: decision.instances.clone(),
                    occurrences: decision.occurrences,
                })
            })
            .collect()
    }

    fn resolve(
        &self,
        root: usize,
        source_roots: &SourceRoots,
        report_package: &str,
    ) -> Vec<SourceSpan> {
        let mut found = BTreeSet::new();
        let mut visiting = BTreeSet::new();
        self.resolve_into(
            root,
            source_roots,
            report_package,
            &mut visiting,
            &mut found,
        );
        found.into_iter().collect()
    }

    fn resolve_into(
        &self,
        index: usize,
        source_roots: &SourceRoots,
        report_package: &str,
        visiting: &mut BTreeSet<usize>,
        found: &mut BTreeSet<SourceSpan>,
    ) {
        if !visiting.insert(index) {
            return;
        }
        match self.locations.get(index) {
            Some(RawLocation::File { file, start, end }) => {
                if let Some(path) = self
                    .files
                    .get(*file)
                    .and_then(|path| source_roots.virtual_path(path, report_package))
                {
                    found.insert(SourceSpan {
                        path,
                        start: start.clone(),
                        end: end.clone(),
                    });
                }
            }
            Some(RawLocation::Name { child }) => {
                self.resolve_into(*child, source_roots, report_package, visiting, found)
            }
            Some(RawLocation::Callsite { callee, caller }) => {
                self.resolve_into(*callee, source_roots, report_package, visiting, found);
                self.resolve_into(*caller, source_roots, report_package, visiting, found);
            }
            Some(RawLocation::Fused { locations }) => {
                for child in locations {
                    self.resolve_into(*child, source_roots, report_package, visiting, found);
                }
            }
            Some(RawLocation::Unknown | RawLocation::Opaque) | None => {}
        }
        visiting.remove(&index);
    }
}

struct SourceRoot {
    package: String,
    directory: PathBuf,
    root_package: bool,
}

struct SourceRoots(Vec<SourceRoot>);

impl SourceRoots {
    fn from_plan(plan: &RenePlan, root_package: &str) -> Self {
        Self(
            plan.nodes
                .iter()
                .filter(|node| {
                    node.package == root_package || node.package == "core" || node.package == "std"
                })
                .map(|node| SourceRoot {
                    package: node.package.clone(),
                    directory: node.dir.join("src"),
                    root_package: node.package == root_package,
                })
                .collect(),
        )
    }

    fn virtual_path(&self, reported: &str, report_package: &str) -> Option<String> {
        let reported_path = Path::new(reported);
        if reported_path.is_absolute() {
            for root in &self.0 {
                if let Ok(relative) = reported_path.strip_prefix(&root.directory) {
                    return virtual_path(root, relative);
                }
            }
            return None;
        }

        let normalized = reported.replace('\\', "/");
        for root in &self.0 {
            let package_prefix = format!("{}/src/", root.package);
            if let Some(relative) = normalized.strip_prefix(&package_prefix) {
                return virtual_path(root, Path::new(relative));
            }
        }
        let relative = normalized.strip_prefix("src/").unwrap_or(&normalized);
        self.0
            .iter()
            .find(|root| root.package == report_package)
            .and_then(|root| virtual_path(root, Path::new(relative)))
    }
}

fn virtual_path(root: &SourceRoot, relative: &Path) -> Option<String> {
    if !relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return None;
    }
    if root.root_package {
        return Some("main.rr".to_owned());
    }
    let relative = relative.to_str()?.replace('\\', "/");
    Some(format!("{}/src/{relative}", root.package))
}

fn ensure_inside_existing(path: &Path, root: &Path) -> Result<()> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", path.display()))?;
    let root = root
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", root.display()))?;
    anyhow::ensure!(
        path.starts_with(&root),
        "{} is outside {}",
        path.display(),
        root.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_the_root_command_without_the_report_sidecar() {
        let inspect: ReneInspect = serde_json::from_value(serde_json::json!({
            "plan": { "nodes": [{
                "package": "playground_x",
                "dir": "/tmp/request/src",
                "commands": [{
                    "target": "playground_x",
                    "emit": "staticlib",
                    "argv": ["rrc", "--package-root", "/tmp/request/src", "--emit", "staticlib", "-o", "/tmp/out.a", "--token-reuse-remarks", "/tmp/out.json", "--extern", "core=/tmp/core.rri"]
                }]
            }] }
        })).unwrap();
        let args = inspect
            .text_command("playground_x", "llvm-ir", Path::new("/tmp/output.ll"))
            .unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|pair| pair == ["--emit", "llvm-ir"]));
        assert!(args.windows(2).any(|pair| pair == ["-o", "/tmp/output.ll"]));
        assert!(!args.iter().any(|arg| arg == "--token-reuse-remarks"));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--extern", "core=/tmp/core.rri"]));
    }

    #[test]
    fn normalizes_cross_package_locations_for_the_source_explorer() {
        let temp = tempfile::tempdir().unwrap();
        let build = temp.path().join("build");
        let core = build.join("core-src/hash");
        let std = temp.path().join("library/std");
        let root = build.join("requests/request-a");
        for directory in [&core, &std, &root] {
            std::fs::create_dir_all(directory.join("src")).unwrap();
        }
        let core_file = core.join("src/lib.rr");
        let std_file = std.join("src/collections/mod.rr");
        std::fs::create_dir_all(std_file.parent().unwrap()).unwrap();
        std::fs::write(&core_file, "pub fn donor() {}\n").unwrap();
        std::fs::write(&std_file, "pub fn sink() {}\n").unwrap();

        let report_path = build.join("playground/deps/libstd.a.token-reuse.json");
        std::fs::create_dir_all(report_path.parent().unwrap()).unwrap();
        std::fs::write(
            &report_path,
            serde_json::to_vec(&serde_json::json!({
                "schema": "reussir.token-reuse.v1",
                "coordinates": {
                    "line_base": 1,
                    "column_base": 1,
                    "column_unit": "utf-8-byte",
                    "end": "exclusive"
                },
                "files": [core_file, std_file],
                "locations": [
                    {"kind": "file", "file": 0, "start": {"line": 1, "column": 1}, "end": {"line": 1, "column": 4}},
                    {"kind": "file", "file": 1, "start": {"line": 1, "column": 5}, "end": {"line": 1, "column": 9}},
                    {"kind": "name", "name": "generic", "child": 1}
                ],
                "decisions": [{
                    "kind": "reuse",
                    "sink": 2,
                    "source": 0,
                    "strategy": "ensure",
                    "score": 2,
                    "available_tokens": 1,
                    "compatible_tokens": 1,
                    "instances": ["_RIexample"],
                    "occurrences": 1
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        let inspect: ReneInspect = serde_json::from_value(serde_json::json!({
            "plan": { "nodes": [
                {"package": "core", "dir": core, "commands": []},
                {"package": "std", "dir": std, "commands": [{
                    "emit": "staticlib",
                    "argv": ["rrc", "--token-reuse-remarks", report_path]
                }]},
                {"package": "playground_x", "dir": root, "commands": []}
            ] }
        }))
        .unwrap();

        let annotations = inspect.load_annotations("playground_x", &build).unwrap();
        assert_eq!(annotations.len(), 1);
        assert_eq!(annotations[0].package, "std");
        assert_eq!(annotations[0].sources[0].path, "core/src/lib.rr");
        assert_eq!(annotations[0].sinks[0].path, "std/src/collections/mod.rr");
    }
}
