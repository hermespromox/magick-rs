//! Engines that execute a case against the pinned reference container or the
//! candidate binary, with timeout, memory and output-size limits and a unique
//! temporary directory per run.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};

use crate::case::{Case, ComparisonMode, Config, Limits, RecordedFile, RecordedOutput, Recording};
use crate::corpus::read_manifest;
use crate::inventory::Provenance;

/// Pinned reference version recorded in provenance.
pub const REFERENCE_VERSION: &str = "7.1.2-38";
/// Pinned reference commit SHA recorded in provenance.
pub const COMMIT_SHA: &str = "66f4398441a0cdc08324962a98b0c472f7df0cee";

/// Kind of resource limit that tripped while running an engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Timeout,
    Memory,
    OutputSize,
}

/// Stable first-line marker returned in limit errors so callers can classify
/// them as `Verdict::ErrorHarness`.
pub fn limit_marker(kind: LimitKind) -> String {
    let name = match kind {
        LimitKind::Timeout => "timeout",
        LimitKind::Memory => "memory",
        LimitKind::OutputSize => "output-size",
    };
    format!("harness-limit: {name}")
}

fn limit_error(kind: LimitKind, detail: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{}\n{detail}", limit_marker(kind))
}

/// Bytes produced by one engine run for one case.
#[derive(PartialEq, Eq, Clone, Debug)]
pub struct EngineOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
    pub files: BTreeMap<String, Vec<u8>>,
    /// Host-specific temporary directory roots used by this engine run. Stream
    /// comparison masks these prefixes to `<work>` so a candidate reporting its
    /// own run directory compares equal to the reference's `/work` path.
    pub temp_roots: Vec<PathBuf>,
}

/// An execution backend for differential cases.
pub trait Engine {
    fn name(&self) -> &str;
    fn run(&self, case: &Case, limits: &Limits) -> anyhow::Result<EngineOutput>;
    /// Pinned reference image reference used by this engine for `config`, when
    /// the engine runs a container image.
    fn reference_digest(&self, _config: Config) -> Option<String> {
        None
    }
}

/// Read `docker/pin/digests.txt` into a config → digest reference map.
pub fn load_digests(path: &Path) -> Result<BTreeMap<Config, String>> {
    let text =
        fs::read_to_string(path).with_context(|| format!("reading digests {}", path.display()))?;
    let prefix = format!("{REFERENCE_VERSION}-");
    let mut digests = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, reference) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| anyhow!("malformed digest entry: {line}"))?;
        let config = match key.strip_prefix(&prefix) {
            Some("q8") => Config::Q8,
            Some("q16") => Config::Q16,
            Some("q16-hdri") => Config::Q16Hdri,
            _ => bail!("unknown configuration key in digests: {key}"),
        };
        let reference = reference.trim();
        if !reference.contains("@sha256:") {
            bail!("reference for {key} is not pinned by digest: {reference}");
        }
        digests.insert(config, reference.to_string());
    }
    Ok(digests)
}

fn is_safe_relative(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let p = Path::new(path);
    if p.is_absolute() {
        return false;
    }
    p.components()
        .all(|component| matches!(component, Component::Normal(_)))
}

pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn resolve_input(corpus_dir: Option<&Path>, input: &str) -> Option<PathBuf> {
    let direct = Path::new(input);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let mut roots = Vec::new();
    if let Some(dir) = corpus_dir {
        roots.push(dir.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("corpus"));
        roots.push(cwd);
    }
    for root in roots {
        for candidate in [root.join(input), root.join("synthetic").join(input)] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if let Ok(manifest) = read_manifest(&root) {
            if let Some(entry) = manifest.entries.iter().find(|entry| entry.id == input) {
                let candidate = root.join(&entry.path);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Copy the case inputs into `<tmp>/in/` and return their staged names.
fn stage_inputs(case: &Case, in_dir: &Path, corpus_dir: Option<&Path>) -> Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    for (index, input) in case.inputs.iter().enumerate() {
        let source =
            resolve_input(corpus_dir, input).ok_or_else(|| anyhow!("input not found: {input}"))?;
        let file_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("invalid input file name: {}", source.display()))?
            .to_string();
        let mut name = file_name;
        if names.contains(&name) {
            name = format!("{index}-{name}");
        }
        fs::copy(&source, in_dir.join(&name)).with_context(|| {
            format!(
                "staging input {} into {}",
                source.display(),
                in_dir.display()
            )
        })?;
        names.push(name);
    }
    Ok(names)
}

/// True when `output` is a literal file name rather than a collection glob.
fn is_literal_output(output: &str) -> bool {
    !output.contains('*') && !output.contains('?') && !output.contains('[')
}

/// Build the CLI arguments: staged inputs, then operations, then every literal
/// output name in order. Glob outputs (e.g. `out-*.png`) are collection
/// patterns only; the output template (e.g. `out-%d.png`) must be listed in
/// `case.operations`, which suite validation enforces.
fn build_arguments(case: &Case, staged_names: &[String], input_prefix: &str) -> Vec<String> {
    let inputs: Vec<String> = staged_names
        .iter()
        .map(|name| format!("{input_prefix}/{name}"))
        .collect();
    let mut args: Vec<String> = Vec::new();
    if let Some(command) = &case.command {
        // Subcommand form: `magick identify <operations> <inputs> <outputs>`.
        args.push(command.clone());
        args.extend(case.operations.iter().cloned());
        args.extend(inputs);
    } else {
        args.extend(inputs);
        args.extend(case.operations.iter().cloned());
    }
    for output in &case.outputs {
        if is_literal_output(output) {
            args.push(output.clone());
        }
    }
    args
}

fn spawn_capped_reader<R>(
    mut reader: R,
    cap: usize,
    exceeded: Arc<AtomicBool>,
) -> thread::JoinHandle<Vec<u8>>
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if buffer.len() <= cap {
                        let remaining = cap + 1 - buffer.len();
                        let take = remaining.min(n);
                        buffer.extend_from_slice(&chunk[..take]);
                    }
                    if buffer.len() > cap {
                        exceeded.store(true, Ordering::SeqCst);
                    }
                }
                Err(_) => break,
            }
        }
        buffer
    })
}

fn kill_process_group(pid: u32) {
    // The candidate runs in its own process group so orphaned children
    // (e.g. a shell that spawned `sleep`) do not keep pipes or the run alive.
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn terminate(child: &mut Child, container_name: Option<&str>) {
    let pid = child.id();
    if let Some(name) = container_name {
        let _ = Command::new("docker")
            .args(["kill", name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        kill_process_group(pid);
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Some(name) = container_name {
        let _ = Command::new("docker")
            .args(["rm", "-f", name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn parse_vmhwm(status: &str) -> Option<u64> {
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

fn read_vmhwm_bytes(pid: u32) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vmhwm(&status)
}

struct ExecOutcome {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_code: i32,
}

/// Join both reader threads only while `deadline` has not passed. Returns `None`
/// when a stream pipe is still held open at the deadline (e.g. by a detached
/// descendant), leaving the reader threads detached instead of blocking.
fn join_streams_before(
    out_handle: thread::JoinHandle<Vec<u8>>,
    err_handle: thread::JoinHandle<Vec<u8>>,
    deadline: Instant,
) -> Option<(Vec<u8>, Vec<u8>)> {
    loop {
        if out_handle.is_finished() && err_handle.is_finished() {
            return Some((
                out_handle.join().unwrap_or_default(),
                err_handle.join().unwrap_or_default(),
            ));
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn run_process(
    cmd: &mut Command,
    limits: &Limits,
    container_name: Option<&str>,
    poll_memory: bool,
    label: &str,
) -> Result<ExecOutcome> {
    let mut child = cmd.spawn().with_context(|| format!("spawning {label}"))?;
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("{label} stdout pipe unavailable"))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("{label} stderr pipe unavailable"))?;
    let exceeded = Arc::new(AtomicBool::new(false));
    let out_handle = spawn_capped_reader(stdout_pipe, limits.max_file_bytes, Arc::clone(&exceeded));
    let err_handle = spawn_capped_reader(stderr_pipe, limits.max_file_bytes, Arc::clone(&exceeded));
    let deadline = Instant::now() + limits.timeout;
    loop {
        if exceeded.load(Ordering::SeqCst) {
            terminate(&mut child, container_name);
            let _ = join_streams_before(
                out_handle,
                err_handle,
                Instant::now() + Duration::from_millis(500),
            );
            return Err(limit_error(
                LimitKind::OutputSize,
                format!(
                    "{label} stdout/stderr exceeded max_file_bytes {}",
                    limits.max_file_bytes
                ),
            ));
        }
        if let Some(status) = child
            .try_wait()
            .with_context(|| format!("waiting for {label}"))?
        {
            // The direct process is reaped, but a descendant it spawned may
            // still hold the stdout/stderr pipes open (`sleep 5 & exit 1`).
            // Kill the residual process group before joining the readers so
            // the harness never blocks on orphaned children.
            if container_name.is_none() {
                kill_process_group(child.id());
            }
            let Some((stdout, stderr)) = join_streams_before(out_handle, err_handle, deadline)
            else {
                return Err(limit_error(
                    LimitKind::Timeout,
                    format!(
                        "{label} exited but its stdout/stderr pipes stayed open until timeout of {}s",
                        limits.timeout.as_secs_f64()
                    ),
                ));
            };
            if stdout.len() > limits.max_file_bytes || stderr.len() > limits.max_file_bytes {
                return Err(limit_error(
                    LimitKind::OutputSize,
                    format!(
                        "{label} stdout/stderr exceeded max_file_bytes {}",
                        limits.max_file_bytes
                    ),
                ));
            }
            return Ok(ExecOutcome {
                stdout,
                stderr,
                exit_code: status.code().unwrap_or(-1),
            });
        }
        if poll_memory {
            if let Some(used) = read_vmhwm_bytes(child.id()) {
                if used > limits.memory_bytes {
                    terminate(&mut child, container_name);
                    let _ = join_streams_before(
                        out_handle,
                        err_handle,
                        Instant::now() + Duration::from_millis(500),
                    );
                    return Err(limit_error(
                        LimitKind::Memory,
                        format!(
                            "{label} VmHWM {used} bytes exceeded memory_bytes {}",
                            limits.memory_bytes
                        ),
                    ));
                }
            }
        }
        if Instant::now() >= deadline {
            terminate(&mut child, container_name);
            let _ = join_streams_before(
                out_handle,
                err_handle,
                Instant::now() + Duration::from_millis(500),
            );
            return Err(limit_error(
                LimitKind::Timeout,
                format!(
                    "{label} exceeded timeout of {}s",
                    limits.timeout.as_secs_f64()
                ),
            ));
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn read_capped_file(path: &Path, cap: usize) -> Result<Vec<u8>> {
    let file = File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut buffer = Vec::new();
    file.take(cap as u64 + 1)
        .read_to_end(&mut buffer)
        .with_context(|| format!("reading {}", path.display()))?;
    if buffer.len() > cap {
        return Err(limit_error(
            LimitKind::OutputSize,
            format!("{} exceeds max_file_bytes {cap}", path.display()),
        ));
    }
    Ok(buffer)
}

fn collect_rel_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_dir() {
            collect_rel_files(root, &path, out)?;
        } else if meta.file_type().is_file() {
            let relative = path.strip_prefix(root)?;
            let name = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            out.push(name);
        } else {
            bail!("unsupported output file type: {}", path.display());
        }
    }
    Ok(())
}

/// Collect every regular file produced in `out_dir`, regardless of the case's
/// declared `outputs` globs: an unexpected extra file must reach comparison so
/// `compare_file_sets` reports it as a divergence.
fn collect_outputs(out_dir: &Path, limits: &Limits) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut relative_files = Vec::new();
    collect_rel_files(out_dir, out_dir, &mut relative_files)?;
    relative_files.sort();
    let mut files = BTreeMap::new();
    let mut total = 0usize;
    for name in relative_files {
        let bytes = read_capped_file(&out_dir.join(&name), limits.max_file_bytes)?;
        total = total
            .checked_add(bytes.len())
            .ok_or_else(|| limit_error(LimitKind::OutputSize, "total output size overflowed"))?;
        if total > limits.max_total_bytes {
            return Err(limit_error(
                LimitKind::OutputSize,
                format!(
                    "total output size {total} exceeds max_total_bytes {}",
                    limits.max_total_bytes
                ),
            ));
        }
        files.insert(name, bytes);
    }
    Ok(files)
}

/// Host temp directory roots of a run, including the canonical path when it
/// differs (e.g. symlinked `TMPDIR`), for path masking during comparison.
fn run_temp_roots(tmp: &Path) -> Vec<PathBuf> {
    let mut roots = vec![tmp.to_path_buf()];
    if let Ok(canonical) = tmp.canonicalize() {
        if canonical != tmp {
            roots.push(canonical);
        }
    }
    roots
}

static CONTAINER_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_container_name() -> String {
    let count = CONTAINER_COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("mrs-ref-{}-{count}", std::process::id())
}

/// Reference engine running the pinned ImageMagick image in a container.
pub struct RefContainerEngine {
    pub digests: BTreeMap<Config, String>,
    pub corpus_dir: PathBuf,
}

impl Engine for RefContainerEngine {
    fn name(&self) -> &str {
        "ref"
    }

    fn reference_digest(&self, config: Config) -> Option<String> {
        self.digests.get(&config).cloned()
    }

    fn run(&self, case: &Case, limits: &Limits) -> anyhow::Result<EngineOutput> {
        let digest = self
            .digests
            .get(&case.config)
            .ok_or_else(|| {
                anyhow!(
                    "no pinned reference digest for config {}",
                    case.config.as_str()
                )
            })?
            .clone();
        let tmp = tempfile::TempDir::new().context("creating unique temp dir for reference run")?;
        let in_dir = tmp.path().join("in");
        let out_dir = tmp.path().join("out");
        let magick_tmp = tmp.path().join("tmp");
        for dir in [&in_dir, &out_dir, &magick_tmp] {
            fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let names = stage_inputs(case, &in_dir, Some(&self.corpus_dir))?;
        let args = build_arguments(case, &names, "/work/in");
        let name = unique_container_name();
        let memory = limits.memory_bytes.to_string();
        let mount = format!("{}:/work:rw", tmp.path().display());
        let mut cmd = Command::new("docker");
        cmd.arg("run")
            .arg("--rm")
            .arg("--name")
            .arg(&name)
            .arg("--network")
            .arg("none")
            .arg("--memory")
            .arg(&memory)
            .arg("--memory-swap")
            .arg(&memory)
            .arg("--pids-limit")
            .arg("256")
            .arg("--read-only")
            .arg("--tmpfs")
            .arg("/tmp:rw,noexec,nosuid,size=64m")
            .arg("-e")
            .arg("MAGICK_TEMPORARY_PATH=/work/tmp")
            .arg("-v")
            .arg(&mount)
            .arg("-w")
            .arg("/work/out")
            .arg(&digest)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let outcome = run_process(&mut cmd, limits, Some(&name), false, "reference container")?;
        let files = collect_outputs(&out_dir, limits)?;
        Ok(EngineOutput {
            stdout: outcome.stdout,
            stderr: outcome.stderr,
            exit_code: outcome.exit_code,
            files,
            temp_roots: run_temp_roots(tmp.path()),
        })
    }
}

/// Candidate engine spawning a local binary inside a unique temporary dir.
pub struct CandidateEngine {
    pub binary: PathBuf,
}

impl Engine for CandidateEngine {
    fn name(&self) -> &str {
        "candidate"
    }

    fn run(&self, case: &Case, limits: &Limits) -> anyhow::Result<EngineOutput> {
        let tmp = tempfile::TempDir::new().context("creating unique temp dir for candidate run")?;
        let in_dir = tmp.path().join("in");
        let out_dir = tmp.path().join("out");
        for dir in [&in_dir, &out_dir] {
            fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let names = stage_inputs(case, &in_dir, None)?;
        let prefix = in_dir.to_string_lossy().to_string();
        let args = build_arguments(case, &names, &prefix);
        let mut cmd = Command::new(&self.binary);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        cmd.args(&args)
            .current_dir(&out_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let label = format!("candidate {}", self.binary.display());
        let outcome = run_process(&mut cmd, limits, None, true, &label)?;
        let files = collect_outputs(&out_dir, limits)?;
        Ok(EngineOutput {
            stdout: outcome.stdout,
            stderr: outcome.stderr,
            exit_code: outcome.exit_code,
            files,
            temp_roots: run_temp_roots(tmp.path()),
        })
    }
}

fn resolve_case_inputs(case: &Case, corpus_dir: &Path) -> Result<Case> {
    let mut resolved = case.clone();
    let mut inputs = Vec::with_capacity(case.inputs.len());
    for input in &case.inputs {
        let path = resolve_input(Some(corpus_dir), input)
            .ok_or_else(|| anyhow!("input not found: {input}"))?;
        let path = path.canonicalize().unwrap_or(path);
        inputs.push(path.to_string_lossy().to_string());
    }
    resolved.inputs = inputs;
    Ok(resolved)
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn is_raster_extension(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    matches!(
        extension.as_deref(),
        Some(
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "tiff"
                | "tif"
                | "webp"
                | "bmp"
                | "pnm"
                | "ppm"
                | "pgm"
                | "pbm"
                | "pam"
        )
    )
}

fn default_comparison(case: &Case, name: &str) -> ComparisonMode {
    if Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return ComparisonMode::Structured {
            ignore_keys: Vec::new(),
        };
    }
    if !is_raster_extension(name) {
        return ComparisonMode::Binary;
    }
    if case.config == Config::Q16Hdri {
        ComparisonMode::PixelsTol {
            max_abs_diff: 0.0,
            allow_out_of_range: true,
        }
    } else {
        ComparisonMode::PixelsExact
    }
}

fn provenance_for(case: &Case, engine_name: &str, reference_digest: Option<String>) -> Provenance {
    Provenance {
        reference_version: REFERENCE_VERSION.to_string(),
        commit_sha: COMMIT_SHA.to_string(),
        configs: vec![case.config.as_str().to_string()],
        command: format!(
            "mrs-harness record --suite {} --config {} --engine {}",
            case.suite,
            case.config.as_str(),
            engine_name
        ),
        reference_digest,
    }
}

/// Run `case` on `engine` and freeze its output files, streams, exit code and
/// provenance into `out_dir` (`recording.json`, `stdout`, `stderr`, outputs).
pub fn record_case(
    engine: &dyn Engine,
    case: &Case,
    limits: &Limits,
    corpus_dir: &Path,
    out_dir: &Path,
) -> anyhow::Result<RecordedOutput> {
    let resolved = resolve_case_inputs(case, corpus_dir)?;
    let output = engine.run(&resolved, limits)?;
    fs::create_dir_all(out_dir)
        .with_context(|| format!("creating recording directory {}", out_dir.display()))?;
    let mut files = Vec::with_capacity(output.files.len());
    for (name, bytes) in &output.files {
        if !is_safe_relative(name) {
            bail!("unsafe output file name: {name}");
        }
        let destination = out_dir.join(name);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        fs::write(&destination, bytes)
            .with_context(|| format!("writing {}", destination.display()))?;
        let expected = sha256_bytes(bytes);
        let written = crate::corpus::sha256_file(&destination);
        if written != expected {
            bail!(
                "recorded file {} sha256 mismatch after writing ({written} != {expected})",
                name
            );
        }
        files.push(RecordedFile {
            name: name.clone(),
            sha256: written,
            bytes_path: name.clone(),
            comparison: default_comparison(case, name),
        });
    }
    fs::write(out_dir.join("stdout"), &output.stdout)
        .with_context(|| format!("writing {}", out_dir.join("stdout").display()))?;
    fs::write(out_dir.join("stderr"), &output.stderr)
        .with_context(|| format!("writing {}", out_dir.join("stderr").display()))?;
    let recording = Recording {
        case: case.clone(),
        provenance: provenance_for(case, engine.name(), engine.reference_digest(case.config)),
        limits: limits.clone(),
        stdout: output.stdout.clone(),
        stderr: output.stderr.clone(),
        exit_code: output.exit_code,
        files: files.clone(),
    };
    let text = serde_json::to_string_pretty(&recording)
        .with_context(|| format!("serialising recording for {}", case.id))?;
    fs::write(out_dir.join("recording.json"), format!("{text}\n"))
        .with_context(|| format!("writing {}", out_dir.join("recording.json").display()))?;
    Ok(RecordedOutput {
        stdout: output.stdout,
        stderr: output.stderr,
        exit_code: output.exit_code,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_markers_are_stable() {
        assert_eq!(limit_marker(LimitKind::Timeout), "harness-limit: timeout");
        assert_eq!(limit_marker(LimitKind::Memory), "harness-limit: memory");
        assert_eq!(
            limit_marker(LimitKind::OutputSize),
            "harness-limit: output-size"
        );
    }

    #[test]
    fn vmhwm_parser_reads_kilobytes() {
        let status = "Name:\tcat\nVmPeak:\t  123456 kB\nVmHWM:\t  65432 kB\n";
        assert_eq!(parse_vmhwm(status), Some(65432 * 1024));
        assert_eq!(parse_vmhwm("Name:\tcat\n"), None);
    }

    #[test]
    fn glob_matches_stars_and_questions() {
        assert!(glob_match("out.*", "out.png"));
        assert!(glob_match("out-*.png", "out-0.png"));
        assert!(glob_match("out-*.png", "out-a/b.png"));
        assert!(glob_match("out?.png", "out1.png"));
        assert!(!glob_match("out?.png", "out12.png"));
        assert!(!glob_match("out-*.png", "in-0.png"));
    }

    #[test]
    fn safe_relative_rejects_traversal() {
        assert!(is_safe_relative("out.png"));
        assert!(is_safe_relative("a/b.png"));
        assert!(!is_safe_relative("../out.png"));
        assert!(!is_safe_relative("/out.png"));
        assert!(!is_safe_relative(""));
    }

    fn case_with(operations: &[&str], outputs: &[&str]) -> Case {
        Case {
            id: "c@q16".into(),
            suite: "s".into(),
            config: Config::Q16,
            command: None,
            inputs: vec![],
            operations: operations.iter().map(|s| s.to_string()).collect(),
            outputs: outputs.iter().map(|s| s.to_string()).collect(),
            expected_exit: 0,
            feature: None,
            variant: None,
        }
    }

    #[test]
    fn build_arguments_appends_literal_outputs_after_percent_operation() {
        let case = case_with(&["-resize", "50%"], &["out.png"]);
        assert_eq!(
            build_arguments(&case, &[], "/work/in"),
            vec!["-resize", "50%", "out.png"]
        );
    }

    #[test]
    fn build_arguments_keeps_glob_template_from_operations() {
        let case = case_with(&["-resize", "50%", "out-%d.png"], &["out-*.png"]);
        assert_eq!(
            build_arguments(&case, &[], "/work/in"),
            vec!["-resize", "50%", "out-%d.png"]
        );
    }

    #[test]
    fn build_arguments_prepends_staged_inputs_in_order() {
        let case = case_with(&["-resize", "50%"], &["a.png", "b.png"]);
        assert_eq!(
            build_arguments(&case, &["in1.png".into(), "in2.png".into()], "/work/in"),
            vec![
                "/work/in/in1.png",
                "/work/in/in2.png",
                "-resize",
                "50%",
                "a.png",
                "b.png"
            ]
        );
    }

    #[test]
    fn build_arguments_places_subcommand_before_operations_and_inputs() {
        let mut case = case_with(&["-format", "%m %wx%h", "out.png"], &[]);
        case.command = Some("identify".into());
        assert_eq!(
            build_arguments(&case, &["image.png".into()], "/work/in"),
            vec![
                "identify",
                "-format",
                "%m %wx%h",
                "out.png",
                "/work/in/image.png"
            ]
        );
    }

    #[test]
    fn reference_digest_is_reported_by_ref_engine() {
        let digests = BTreeMap::from([(Config::Q16, "repo@sha256:abc".to_string())]);
        let engine = RefContainerEngine {
            digests,
            corpus_dir: PathBuf::from("corpus"),
        };
        assert_eq!(
            engine.reference_digest(Config::Q16),
            Some("repo@sha256:abc".to_string())
        );
        assert_eq!(engine.reference_digest(Config::Q8), None);
    }
}
