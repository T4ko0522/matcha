use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    AdapterDescriptor, ArtifactError, ConversionMode, Dataset, EngineRequest, EngineResponse,
    HashedInput, ProtocolError, ResponseStatus, sha256_file, write_json_atomic, write_jsonl_atomic,
};

const ADAPTER_STARTUP_DEADLINE: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
pub struct ProcessAdapterConfig {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub candidate_limit: usize,
    pub deadline: Duration,
    pub mode: ConversionMode,
    pub use_context: bool,
    pub warmup_reading: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AdapterRun {
    pub descriptor: AdapterDescriptor,
    pub responses: Vec<EngineResponse>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AdapterRunManifest {
    pub schema_version: u32,
    pub descriptor: AdapterDescriptor,
    pub dataset: HashedInput,
    pub executable: String,
    pub arguments: Vec<String>,
    pub candidate_limit: usize,
    pub deadline_ms: u64,
    pub mode: ConversionMode,
    pub use_context: bool,
    pub warmup_reading: Option<String>,
    pub responses_sha256: String,
}

#[derive(Debug, Error)]
pub enum AdapterRunError {
    #[error("candidate limit must be greater than zero")]
    ZeroCandidateLimit,
    #[error("adapter deadline must be greater than zero")]
    ZeroDeadline,
    #[error("failed to start adapter {path}: {source}")]
    Spawn {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("adapter process did not expose piped {0}")]
    MissingPipe(&'static str),
    #[error("adapter descriptor timed out")]
    DescriptorTimeout,
    #[error("failed to read adapter output: {0}")]
    Read(#[source] io::Error),
    #[error("failed to write adapter request: {0}")]
    Write(#[source] io::Error),
    #[error("invalid adapter descriptor: {0}")]
    InvalidDescriptor(#[source] serde_json::Error),
    #[error("adapter identity changed after restart")]
    DescriptorChanged,
    #[error("adapter warmup timed out")]
    WarmupTimeout,
    #[error("adapter warmup failed: {0}")]
    WarmupFailed(String),
    #[error(transparent)]
    InvalidRequest(#[from] ProtocolError),
    #[error("failed to serialize adapter request: {0}")]
    SerializeRequest(#[source] serde_json::Error),
    #[error("invalid adapter response: {0}")]
    InvalidResponse(#[source] serde_json::Error),
    #[error(
        "adapter response identity mismatch: expected case={expected_case} request={expected_request}, got case={actual_case} request={actual_request}"
    )]
    ResponseIdentityMismatch {
        expected_case: String,
        expected_request: String,
        actual_case: String,
        actual_request: String,
    },
    #[error("output directory already exists: {0}")]
    OutputExists(PathBuf),
    #[error("failed to create output directory {path}: {source}")]
    CreateOutputDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
}

/// Runs a line-oriented persistent adapter, restarting it after a timeout.
///
/// The adapter writes one [`AdapterDescriptor`] JSON line at startup, then
/// exchanges one [`EngineResponse`] JSON line for each [`EngineRequest`] line.
///
/// # Errors
///
/// Returns an error for invalid configuration, process/protocol failures, or
/// mismatched response identities. A request deadline is recorded as a timeout
/// response so that failed attempts remain in the benchmark population.
pub fn run_process_adapter(
    dataset: &Dataset,
    config: &ProcessAdapterConfig,
) -> Result<AdapterRun, AdapterRunError> {
    if config.candidate_limit == 0 {
        return Err(AdapterRunError::ZeroCandidateLimit);
    }
    if config.deadline.is_zero() {
        return Err(AdapterRunError::ZeroDeadline);
    }

    let (mut session, descriptor) = AdapterSession::start(config)?;
    if let Some(reading) = &config.warmup_reading {
        let request = EngineRequest {
            case_id: "__warmup__".to_owned(),
            request_id: "warmup-1".to_owned(),
            mode: config.mode.clone(),
            reading: reading.clone(),
            left_context: None,
            candidate_limit: config.candidate_limit,
            deadline_ms: u64::try_from(config.deadline.as_millis()).unwrap_or(u64::MAX),
        };
        request.validate(&descriptor.capabilities)?;
        match session.exchange(&request, config.deadline)? {
            Exchange::Response(response, _) => {
                if response.case_id != request.case_id || response.request_id != request.request_id
                {
                    return Err(AdapterRunError::ResponseIdentityMismatch {
                        expected_case: request.case_id,
                        expected_request: request.request_id,
                        actual_case: response.case_id,
                        actual_request: response.request_id,
                    });
                }
                if response.status != ResponseStatus::Success {
                    return Err(AdapterRunError::WarmupFailed(
                        response
                            .error
                            .unwrap_or_else(|| "unknown adapter error".to_owned()),
                    ));
                }
            }
            Exchange::Timeout(_) => return Err(AdapterRunError::WarmupTimeout),
        }
    }
    let mut responses = Vec::with_capacity(dataset.cases().len());

    for (index, case) in dataset.cases().iter().enumerate() {
        let request = EngineRequest {
            case_id: case.id.clone(),
            request_id: format!("request-{}", index + 1),
            mode: config.mode.clone(),
            reading: case.reading.clone(),
            left_context: config
                .use_context
                .then(|| case.left_context.clone())
                .flatten(),
            candidate_limit: config.candidate_limit,
            deadline_ms: u64::try_from(config.deadline.as_millis()).unwrap_or(u64::MAX),
        };
        request.validate(&descriptor.capabilities)?;

        match session.exchange(&request, config.deadline)? {
            Exchange::Response(mut response, duration) => {
                if response.case_id != request.case_id || response.request_id != request.request_id
                {
                    return Err(AdapterRunError::ResponseIdentityMismatch {
                        expected_case: request.case_id,
                        expected_request: request.request_id,
                        actual_case: response.case_id,
                        actual_request: response.request_id,
                    });
                }
                response.duration_ns = Some(duration_ns(duration));
                responses.push(response);
            }
            Exchange::Timeout(duration) => {
                responses.push(EngineResponse {
                    case_id: request.case_id,
                    request_id: request.request_id,
                    status: ResponseStatus::Timeout,
                    candidates: Vec::new(),
                    truncated: true,
                    error: Some("deadline exceeded".to_owned()),
                    duration_ns: Some(duration_ns(duration)),
                    engine_duration_ns: None,
                });
                session.terminate();
                if index + 1 < dataset.cases().len() {
                    let (new_session, restarted_descriptor) = AdapterSession::start(config)?;
                    if restarted_descriptor != descriptor {
                        return Err(AdapterRunError::DescriptorChanged);
                    }
                    session = new_session;
                }
            }
        }
    }

    session.terminate();
    Ok(AdapterRun {
        descriptor,
        responses,
    })
}

/// Writes raw adapter responses, its descriptor, and a hashed run manifest.
///
/// # Errors
///
/// Returns an error if the destination exists or any artifact cannot be written.
pub fn write_adapter_run(
    output_directory: impl AsRef<std::path::Path>,
    dataset_path: impl AsRef<std::path::Path>,
    config: &ProcessAdapterConfig,
    run: &AdapterRun,
) -> Result<AdapterRunManifest, AdapterRunError> {
    let output_directory = output_directory.as_ref();
    if output_directory.exists() {
        return Err(AdapterRunError::OutputExists(
            output_directory.to_path_buf(),
        ));
    }
    std::fs::create_dir_all(output_directory).map_err(|source| {
        AdapterRunError::CreateOutputDirectory {
            path: output_directory.to_path_buf(),
            source,
        }
    })?;
    let responses_path = output_directory.join("responses.jsonl");
    write_jsonl_atomic(&responses_path, &run.responses)?;
    write_json_atomic(output_directory.join("adapter.json"), &run.descriptor)?;
    let dataset_path = dataset_path.as_ref();
    let manifest = AdapterRunManifest {
        schema_version: 1,
        descriptor: run.descriptor.clone(),
        dataset: HashedInput {
            path: dataset_path.display().to_string(),
            sha256: sha256_file(dataset_path)?,
        },
        executable: config.executable.display().to_string(),
        arguments: config.arguments.clone(),
        candidate_limit: config.candidate_limit,
        deadline_ms: u64::try_from(config.deadline.as_millis()).unwrap_or(u64::MAX),
        mode: config.mode.clone(),
        use_context: config.use_context,
        warmup_reading: config.warmup_reading.clone(),
        responses_sha256: sha256_file(&responses_path)?,
    };
    write_json_atomic(output_directory.join("run.json"), &manifest)?;
    Ok(manifest)
}

enum Exchange {
    Response(EngineResponse, Duration),
    Timeout(Duration),
}

struct AdapterSession {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Result<String, io::Error>>,
}

impl AdapterSession {
    fn start(config: &ProcessAdapterConfig) -> Result<(Self, AdapterDescriptor), AdapterRunError> {
        let mut child = spawn_child(config)?;
        let input = child
            .stdin
            .take()
            .ok_or(AdapterRunError::MissingPipe("stdin"))?;
        let output = child
            .stdout
            .take()
            .ok_or(AdapterRunError::MissingPipe("stdout"))?;
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let is_error = line.is_err();
                if sender.send(line).is_err() || is_error {
                    break;
                }
            }
        });

        let mut session = Self {
            child,
            input: Some(input),
            output: receiver,
        };
        let descriptor_line = match session.output.recv_timeout(ADAPTER_STARTUP_DEADLINE) {
            Ok(Ok(line)) => line,
            Ok(Err(error)) => return Err(AdapterRunError::Read(error)),
            Err(RecvTimeoutError::Timeout) => {
                session.terminate();
                return Err(AdapterRunError::DescriptorTimeout);
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(AdapterRunError::Read(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "adapter exited before descriptor",
                )));
            }
        };
        let descriptor =
            serde_json::from_str(&descriptor_line).map_err(AdapterRunError::InvalidDescriptor)?;
        Ok((session, descriptor))
    }

    fn exchange(
        &mut self,
        request: &EngineRequest,
        deadline: Duration,
    ) -> Result<Exchange, AdapterRunError> {
        let started = Instant::now();
        let input = self.input.as_mut().ok_or_else(|| {
            AdapterRunError::Write(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "adapter input is closed",
            ))
        })?;
        serde_json::to_writer(&mut *input, request).map_err(AdapterRunError::SerializeRequest)?;
        input.write_all(b"\n").map_err(AdapterRunError::Write)?;
        input.flush().map_err(AdapterRunError::Write)?;

        match self.output.recv_timeout(deadline) {
            Ok(Ok(line)) => {
                let response =
                    serde_json::from_str(&line).map_err(AdapterRunError::InvalidResponse)?;
                Ok(Exchange::Response(response, started.elapsed()))
            }
            Ok(Err(error)) => Err(AdapterRunError::Read(error)),
            Err(RecvTimeoutError::Timeout) => Ok(Exchange::Timeout(started.elapsed())),
            Err(RecvTimeoutError::Disconnected) => Err(AdapterRunError::Read(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "adapter exited before response",
            ))),
        }
    }

    fn terminate(&mut self) {
        self.input.take();
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

impl Drop for AdapterSession {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn duration_ns(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

fn spawn_child(config: &ProcessAdapterConfig) -> Result<Child, AdapterRunError> {
    const RETRIES: usize = 10;
    for attempt in 0..=RETRIES {
        let result = Command::new(&config.executable)
            .args(&config.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        match result {
            Ok(child) => return Ok(child),
            Err(source)
                if source.kind() == io::ErrorKind::ExecutableFileBusy && attempt < RETRIES =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(source) => {
                return Err(AdapterRunError::Spawn {
                    path: config.executable.clone(),
                    source,
                });
            }
        }
    }
    unreachable!("the retry loop either returns a child or the last spawn error")
}
