//! `/api/compile` request handler.
//!
//! Rene owns the complete package graph: the embedded `core`, the staged
//! `std` dependency, the runtime, interfaces, and artifact commands. Run mode
//! consumes Rene's WebAssembly executable. Text modes rewrite Rene's exact
//! root command to a non-linking emission, retaining every resolved extern and
//! source root. Both paths return normalized token-reuse annotations.

use crate::config::Config;
use crate::remarks::{ReneInspect, TokenReuseAnnotation};
use anyhow::{Context, Result};
use axum::extract::State;
use axum::Json;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::{Builder as TempBuilder, TempDir};
use tokio::process::Command;
use tokio::sync::Mutex;

const TARGET: &str = "wasm32-wasip1";
const PROFILE: &str = "playground";
static RENE_LOCK: Mutex<()> = Mutex::const_new(());

#[derive(Deserialize)]
pub struct CompileRequest {
    source: String,
    mode: String,
    /// Optimization level: "none" | "default" | "size" | "aggressive".
    #[serde(default = "default_opt")]
    opt: String,
    /// Pass `--reuse-across-call` through Rene to rrc.
    #[serde(default)]
    reuse_across_call: bool,
}

fn default_opt() -> String {
    "none".to_owned()
}

#[derive(Serialize)]
pub struct CompileResponse {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wasm: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<TokenReuseAnnotation>,
}

impl CompileResponse {
    fn text(output: String, annotations: Vec<TokenReuseAnnotation>) -> Self {
        Self {
            success: true,
            output: Some(output),
            wasm: None,
            error: None,
            annotations,
        }
    }

    fn wasm(bytes: Vec<u8>, annotations: Vec<TokenReuseAnnotation>) -> Self {
        Self {
            success: true,
            output: None,
            wasm: Some(B64.encode(bytes)),
            error: None,
            annotations,
        }
    }

    fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            output: None,
            wasm: None,
            error: Some(msg.into()),
            annotations: Vec::new(),
        }
    }
}

pub async fn handle(
    State(cfg): State<Arc<Config>>,
    Json(req): Json<CompileRequest>,
) -> Json<CompileResponse> {
    let opt = match req.opt.as_str() {
        "none" | "default" | "size" | "aggressive" => req.opt.as_str(),
        _ => "none",
    };
    let result = match req.mode.as_str() {
        "llvm-ir" | "asm" | "mlir" => compile_text(&cfg, &req, opt).await,
        "run" => compile_run(&cfg, &req, opt).await,
        other => Err(anyhow::anyhow!("unknown mode: {other}")),
    };

    Json(match result {
        Ok(response) => response,
        Err(error) => CompileResponse::err(error.to_string()),
    })
}

async fn compile_run(cfg: &Config, req: &CompileRequest, opt: &str) -> Result<CompileResponse> {
    // Rene uses an exclusive redb database in the shared build directory.
    let rene_guard = RENE_LOCK.lock().await;
    let package = PackageDir::new(cfg, &req.source, opt, req.reuse_across_call, true)?;
    let output = run_rene(cfg, &package, true).await?;
    let inspect = inspect_rene(cfg, &package).await?;
    let annotations = inspect.load_annotations(package.name(), &cfg.compiler.build_dir)?;
    drop(rene_guard);
    let artifact = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .next_back()
        .map(PathBuf::from)
        .context("rene returned no WASM artifact path")?;
    ensure_inside(&artifact, &cfg.compiler.build_dir)
        .context("rene returned an artifact outside compiler.build_dir")?;

    let stripped = package.root().join("playground.stripped.wasm");
    std::fs::copy(&artifact, &stripped).with_context(|| {
        format!(
            "failed to copy {} to {} before stripping",
            artifact.display(),
            stripped.display()
        )
    })?;
    // GNU strip and LLVM strip both support stripping in place. LLVM's
    // objcopy-based wrapper is not consistent across distributions about
    // accepting `-o`, so avoid the output-path extension entirely.
    let args = [OsStr::new("--strip-all"), stripped.as_os_str()];
    let strip_out = run_sandboxed(
        cfg,
        &cfg.compiler.llvm_strip_path,
        args,
        Duration::from_secs(cfg.compiler.compile_timeout_secs),
    )
    .await
    .context("failed to strip WASM")?;
    ensure_success("llvm-strip", &strip_out)?;

    let wasm = std::fs::read(&stripped)
        .with_context(|| format!("stripped WASM not found at {}", stripped.display()))?;
    Ok(CompileResponse::wasm(wasm, annotations))
}

async fn compile_text(cfg: &Config, req: &CompileRequest, opt: &str) -> Result<CompileResponse> {
    // Rene uses an exclusive redb database in the shared build directory.
    let rene_guard = RENE_LOCK.lock().await;
    let package = PackageDir::new(cfg, &req.source, opt, req.reuse_across_call, false)?;
    run_rene(cfg, &package, false).await?;
    let inspect = inspect_rene(cfg, &package).await?;
    let annotations = inspect.load_annotations(package.name(), &cfg.compiler.build_dir)?;

    let (emit, extension) = match req.mode.as_str() {
        "llvm-ir" => ("llvm-ir", "ll"),
        "asm" => ("asm", "s"),
        "mlir" => ("mlir", "mlir"),
        _ => unreachable!(),
    };
    let output_path = package.root().join(format!("output.{extension}"));
    let args = inspect.text_command(package.name(), emit, &output_path)?;

    let out = run_sandboxed(
        cfg,
        &cfg.compiler.rrc_path,
        args,
        Duration::from_secs(cfg.compiler.compile_timeout_secs),
    )
    .await
    .context("failed to run rrc")?;
    ensure_success("rrc", &out)?;
    drop(rene_guard);

    let text = std::fs::read_to_string(&output_path)
        .with_context(|| format!("rrc output not found at {}", output_path.display()))?;
    Ok(CompileResponse::text(text, annotations))
}

struct PackageDir {
    _temp: TempDir,
    root: PathBuf,
    name: String,
    manifest: PathBuf,
}

impl PackageDir {
    fn new(
        cfg: &Config,
        source: &str,
        opt: &str,
        reuse_across_call: bool,
        executable: bool,
    ) -> Result<Self> {
        let requests = cfg.compiler.build_dir.join("requests");
        std::fs::create_dir_all(&requests)
            .with_context(|| format!("cannot create {}", requests.display()))?;
        let temp = TempBuilder::new()
            .prefix("request-")
            .tempdir_in(&requests)
            .context("failed to create request directory")?;
        let root = temp.path().to_owned();
        let suffix = root
            .file_name()
            .and_then(OsStr::to_str)
            .context("request directory has no UTF-8 file name")?
            .replace('-', "_");
        let name = format!("playground_{suffix}");
        let source_dir = root.join("src");
        std::fs::create_dir(&source_dir).context("failed to create package source directory")?;
        let source_path = source_dir.join("lib.rr");
        std::fs::write(&source_path, source).context("failed to write Reussir source")?;

        let target_kind = if executable {
            "executable"
        } else {
            "staticlib"
        };
        let std_path = cfg.compiler.library_dir.join("std");
        let std_path = serde_json::to_string(&std_path.to_string_lossy())
            .context("cannot encode std package path")?;
        let manifest_text = format!(
            r#"{{
  package = {{ name = "{name}", version = "0.1.0" }},
  dependencies.std = {{ path = {std_path}, version = "^0.1" }},
  targets.{name} = {{ kind = '{target_kind} }},
  profiles.{PROFILE} = {{
    opt = "{opt}",
    debug = false,
    reuse_across_call = {reuse_across_call},
  }},
}}
"#
        );
        let manifest = root.join("rene.ncl");
        std::fs::write(&manifest, manifest_text).context("failed to write Rene manifest")?;

        Ok(Self {
            _temp: temp,
            root,
            name,
            manifest,
        })
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn name(&self) -> &str {
        &self.name
    }
}

async fn run_rene(cfg: &Config, package: &PackageDir, executable: bool) -> Result<String> {
    let mut args: Vec<OsString> = vec![
        OsString::from("build"),
        OsString::from("--manifest-path"),
        package.manifest.as_os_str().to_owned(),
        OsString::from("--build-dir"),
        cfg.compiler.build_dir.as_os_str().to_owned(),
        OsString::from("--profile"),
        OsString::from(PROFILE),
        OsString::from("--target"),
        OsString::from(TARGET),
    ];
    args.push(OsString::from(if executable { "--bin" } else { "--lib" }));
    args.push(OsString::from(package.name()));
    args.push(OsString::from("--token-reuse-remarks"));
    let out = run_sandboxed(
        cfg,
        &cfg.compiler.rene_path,
        args,
        Duration::from_secs(cfg.compiler.build_timeout_secs),
    )
    .await
    .context("failed to run rene")?;
    ensure_success("rene", &out)?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

async fn inspect_rene(cfg: &Config, package: &PackageDir) -> Result<ReneInspect> {
    let args: Vec<OsString> = vec![
        OsString::from("inspect"),
        OsString::from("--manifest-path"),
        package.manifest.as_os_str().to_owned(),
        OsString::from("--build-dir"),
        cfg.compiler.build_dir.as_os_str().to_owned(),
        OsString::from("--profile"),
        OsString::from(PROFILE),
        OsString::from("--target"),
        OsString::from(TARGET),
        OsString::from("--frozen"),
        OsString::from("--commands"),
        OsString::from("--token-reuse-remarks"),
    ];
    let out = run_sandboxed(
        cfg,
        &cfg.compiler.rene_path,
        args,
        Duration::from_secs(cfg.compiler.compile_timeout_secs),
    )
    .await
    .context("failed to inspect Rene's command plan")?;
    ensure_success("rene inspect", &out)?;
    serde_json::from_slice(&out.stdout).context("rene inspect returned invalid JSON")
}

async fn run_sandboxed<I, S>(
    cfg: &Config,
    program: &Path,
    args: I,
    timeout: Duration,
) -> Result<std::process::Output>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let extra_ro = tool_ro_paths(cfg);
    let extra_ro_refs: Vec<&Path> = extra_ro.iter().map(PathBuf::as_path).collect();
    let mut command: Command = crate::sandbox::wrap(
        &cfg.sandbox,
        program,
        args,
        &cfg.compiler.build_dir,
        &extra_ro_refs,
    )?;
    command
        .env("CARGO_HOME", cfg.compiler.cargo_home())
        .env("TMPDIR", cfg.compiler.build_dir.join("tmp"))
        .env(
            "REUSSIR_RUSTC",
            resolve_program("rustc", cfg.compiler.rustc_path.as_deref())?,
        )
        .env(
            "REUSSIR_CARGO",
            resolve_program("cargo", cfg.compiler.cargo_path.as_deref())?,
        )
        .env("REUSSIR_RRC", &cfg.compiler.rrc_path)
        .env("PATH", tool_path(cfg)?)
        .current_dir(&cfg.compiler.build_dir)
        .kill_on_drop(true);
    tokio::time::timeout(timeout, command.output())
        .await
        .with_context(|| {
            format!(
                "{} timed out after {}s",
                program.display(),
                timeout.as_secs()
            )
        })?
        .with_context(|| format!("failed to spawn {}", program.display()))
}

fn resolve_program(name: &str, configured: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = configured {
        anyhow::ensure!(
            path.is_file(),
            "configured {name} does not exist: {}",
            path.display()
        );
        return absolute_path(path)
            .with_context(|| format!("cannot resolve configured {name}: {}", path.display()));
    }
    let path = std::env::var_os("PATH").context("PATH is not set")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(name);
        if candidate.is_file() {
            return absolute_path(&candidate)
                .with_context(|| format!("cannot resolve {name}: {}", candidate.display()));
        }
    }
    anyhow::bail!("cannot find {name} on PATH")
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    Ok(std::env::current_dir()
        .context("cannot resolve current directory")?
        .join(path))
}

fn tool_path(cfg: &Config) -> Result<OsString> {
    let mut entries = Vec::new();
    for program in [&cfg.compiler.rrc_path, &cfg.compiler.rene_path] {
        if let Some(parent) = program.parent() {
            entries.push(parent.to_owned());
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        entries.extend(std::env::split_paths(&path));
    }
    std::env::join_paths(entries).context("cannot construct compiler PATH")
}

fn tool_ro_paths(cfg: &Config) -> Vec<PathBuf> {
    let mut paths = cfg.compiler.toolchain_ro_paths.clone();
    paths.push(cfg.compiler.library_dir.clone());
    for program in [
        &cfg.compiler.rrc_path,
        &cfg.compiler.rene_path,
        &cfg.compiler.llvm_strip_path,
    ] {
        if let Some(parent) = program.parent() {
            if !parent.as_os_str().is_empty() {
                paths.push(parent.to_owned());
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn ensure_success(name: &str, output: &std::process::Output) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    anyhow::bail!("{name} failed:\n{stdout}{stderr}")
}

fn ensure_inside(path: &Path, root: &Path) -> Result<()> {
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
    fn response_omits_unused_payloads() {
        let json =
            serde_json::to_value(CompileResponse::text("ok".to_owned(), Vec::new())).unwrap();
        assert_eq!(json["output"], "ok");
        assert!(json.get("wasm").is_none());
        assert!(json.get("error").is_none());
    }

    #[test]
    fn default_optimization_is_none() {
        assert_eq!(default_opt(), "none");
    }
}
