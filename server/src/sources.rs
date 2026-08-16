//! Read-only standard-library source API.

use crate::config::Config;
use anyhow::{Context, Result};
use axum::extract::State;
use axum::Json;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Serialize)]
pub struct SourceFile {
    pub package: &'static str,
    pub path: String,
    pub content: String,
}

#[derive(Serialize)]
pub struct SourcesResponse {
    pub files: Vec<SourceFile>,
}

pub async fn handle(State(cfg): State<Arc<Config>>) -> Json<SourcesResponse> {
    match load(&cfg.compiler.library_dir) {
        Ok(files) => Json(SourcesResponse { files }),
        Err(error) => {
            tracing::error!(%error, "failed to load standard-library sources");
            Json(SourcesResponse { files: Vec::new() })
        }
    }
}

pub fn load(library_dir: &Path) -> Result<Vec<SourceFile>> {
    let mut files = Vec::new();
    for package in ["core", "std"] {
        let source_root = library_dir.join(package).join("src");
        collect(package, &source_root, &source_root, &mut files)?;
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

fn collect(
    package: &'static str,
    source_root: &Path,
    directory: &Path,
    files: &mut Vec<SourceFile>,
) -> Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .with_context(|| format!("cannot read {}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()?;
    entries.sort();

    for path in entries {
        let metadata = std::fs::symlink_metadata(&path)
            .with_context(|| format!("cannot inspect {}", path.display()))?;
        if metadata.file_type().is_symlink() {
            anyhow::bail!("library source must not be a symlink: {}", path.display());
        }
        if metadata.is_dir() {
            collect(package, source_root, &path, files)?;
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("rr") {
            continue;
        }
        let relative = path
            .strip_prefix(source_root)
            .context("source escaped its package root")?;
        let relative = relative
            .to_str()
            .context("library source path is not UTF-8")?
            .replace('\\', "/");
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        files.push(SourceFile {
            package,
            path: format!("{package}/src/{relative}"),
            content,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_sources_are_rr_only_and_stably_sorted() {
        let temp = tempfile::tempdir().unwrap();
        for package in ["core", "std"] {
            let src = temp.path().join(package).join("src");
            std::fs::create_dir_all(src.join("nested")).unwrap();
            std::fs::write(src.join("lib.rr"), "pub fn item() {}\n").unwrap();
            std::fs::write(src.join("nested/mod.rr"), "").unwrap();
            std::fs::write(src.join("ignored.txt"), "not source").unwrap();
        }
        let files = load(temp.path()).unwrap();
        assert!(files.iter().any(|file| file.path == "core/src/lib.rr"));
        assert!(files.iter().any(|file| file.path == "std/src/lib.rr"));
        assert!(files.windows(2).all(|pair| pair[0].path < pair[1].path));
        assert!(files.iter().all(|file| file.path.ends_with(".rr")));
    }
}
