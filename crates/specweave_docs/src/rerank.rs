//! The local reranker: `llama-server` from the official llama.cpp release, run as a child
//! process on localhost with the Qwen3 reranker model. It only orders paragraphs; the text
//! returned to agents always comes from the index.

use std::{
    io::{Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Value, json};

/// A file SpecWeave downloads into the models folder, checked against its SHA-256.
pub struct Download {
    pub url: &'static str,
    pub sha256: &'static str,
    /// The name of the downloaded file in the models folder.
    pub file: &'static str,
}

/// The llama.cpp release whose `llama-server` runs the models.
pub const LLAMA_VERSION: &str = "b13712";

#[cfg(windows)]
pub const LLAMA_SERVER: Download = Download {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13712/llama-b13712-bin-win-vulkan-x64.zip",
    sha256: "af10159ab94a14ed420f0b47107d6e912bf9385e6729e8991a0d27692c9e865b",
    file: "llama-b13712-bin-win-vulkan-x64.zip",
};

#[cfg(not(windows))]
pub const LLAMA_SERVER: Download = Download {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13712/llama-b13712-bin-ubuntu-vulkan-x64.tar.gz",
    sha256: "f6726919c8a77998565524a2e872303b9a4219947d20976e0867c845b98beb6b",
    file: "llama-b13712-bin-ubuntu-vulkan-x64.tar.gz",
};

/// Qwen3-Reranker-0.6B (Apache-2.0) in GGUF, converted by the maintainers of llama.cpp.
pub const RERANKER: Download = Download {
    url: "https://huggingface.co/ggml-org/Qwen3-Reranker-0.6B-Q8_0-GGUF/resolve/a02f48bb4f057028298c21fa033da2b30d7742d5/qwen3-reranker-0.6b-q8_0.gguf",
    sha256: "22c9979ce4fbcdc5acdc310c6641c32797eff1aa980b8f7a2db8a8ea23429a48",
    file: "qwen3-reranker-0.6b-q8_0.gguf",
};

/// The folder of the models next to the index file.
pub fn models_directory(index_path: &Path) -> PathBuf {
    index_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("models")
}

/// The folder the llama.cpp release is unpacked into, inside the models folder. The Windows
/// archive holds its files at the top, the Linux one in a folder of this name.
pub fn llama_directory(models: &Path) -> PathBuf {
    models.join(format!("llama-{LLAMA_VERSION}"))
}

pub fn llama_server_executable(models: &Path) -> PathBuf {
    llama_directory(models).join(format!("llama-server{}", std::env::consts::EXE_SUFFIX))
}

/// Scores how well each document answers a query: higher is better.
pub trait Rerank {
    fn scores(&mut self, query: &str, documents: &[String]) -> Result<Vec<f32>>;
}

/// The longest document sent to the reranker, in characters: its context window is shared by
/// the server slots, and the start of a paragraph says what it is about.
const MAX_DOCUMENT_CHARACTERS: usize = 1_800;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// `llama-server` with the reranker model, killed when dropped.
pub struct LlamaServer {
    child: util::process::Child,
    port: u16,
    api_key: String,
    /// Why the server stopped answering; a broken server is not used again.
    broken: Option<String>,
}

impl LlamaServer {
    pub fn start(executable: &Path, model: &Path) -> Result<Self> {
        let port = free_port()?;
        let api_key = uuid::Uuid::new_v4().simple().to_string();
        let mut command = Command::new(executable);
        command
            .arg("--model")
            .arg(model)
            .args(["--reranking", "--no-webui", "--host", "127.0.0.1"])
            .args(["--port", &port.to_string()])
            .args([
                "--n-gpu-layers",
                "999",
                "--ctx-size",
                "8192",
                "--parallel",
                "4",
            ])
            .args(["--batch-size", "2048", "--ubatch-size", "2048"])
            // In the environment rather than on the command line, where other users can read it.
            .env("LLAMA_API_KEY", &api_key);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let child =
            util::process::Child::spawn(command, Stdio::null(), Stdio::null(), Stdio::null())
                .with_context(|| format!("starting {}", executable.display()))?;
        let mut server = Self {
            child,
            port,
            api_key,
            broken: None,
        };
        server.wait_until_ready()?;
        Ok(server)
    }

    fn wait_until_ready(&mut self) -> Result<()> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_status().context("checking llama-server")? {
                bail!("llama-server exited while loading the model ({status})");
            }
            if let Ok((200, _)) = request(self.port, &self.api_key, "GET", "/health", None) {
                return Ok(());
            }
            if start.elapsed() > STARTUP_TIMEOUT {
                bail!("llama-server did not load the model within {STARTUP_TIMEOUT:?}");
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Why the server can no longer be used: it exited, or a request to it failed.
    pub fn broken(&mut self) -> Option<String> {
        if self.broken.is_none()
            && let Ok(Some(status)) = self.child.try_status()
        {
            self.broken = Some(format!("llama-server exited ({status})"));
        }
        self.broken.clone()
    }

    fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<f32>> {
        let documents: Vec<&str> = documents
            .iter()
            .map(
                |document| match document.char_indices().nth(MAX_DOCUMENT_CHARACTERS) {
                    Some((cut, _)) => &document[..cut],
                    None => document.as_str(),
                },
            )
            .collect();
        let body = json!({ "query": query, "documents": documents });
        let (status, response) =
            request(self.port, &self.api_key, "POST", "/v1/rerank", Some(&body))?;
        if status != 200 {
            bail!("llama-server answered {status}: {response}");
        }
        rerank_scores(&response, documents.len())
    }
}

impl Rerank for LlamaServer {
    fn scores(&mut self, query: &str, documents: &[String]) -> Result<Vec<f32>> {
        let scores = self.rerank(query, documents);
        if let Err(error) = &scores {
            self.broken = Some(format!("{error:#}"));
        }
        scores
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        // Waiting reaps the process, which exits at once once killed.
        if self.child.kill().is_ok() {
            smol::block_on(self.child.status()).ok();
        }
    }
}

/// Starts `llama-server` on the first request and keeps it for the life of the process.
pub struct RerankService {
    models: PathBuf,
    state: ServiceState,
}

enum ServiceState {
    Idle,
    Running(LlamaServer),
    Failed(String),
}

impl RerankService {
    pub fn new(models: PathBuf) -> Self {
        Self {
            models,
            state: ServiceState::Idle,
        }
    }

    /// The running reranker, or why there is none. Missing models are checked on every call,
    /// so a download takes effect without a restart; a server that failed is not started again.
    pub fn reranker(&mut self) -> std::result::Result<&mut dyn Rerank, String> {
        if let ServiceState::Running(server) = &mut self.state
            && let Some(reason) = server.broken()
        {
            self.state = ServiceState::Failed(format!("the local reranker stopped: {reason}"));
        }
        if matches!(self.state, ServiceState::Idle) {
            let executable = llama_server_executable(&self.models);
            let model = self.models.join(RERANKER.file);
            if !executable.is_file() || !model.is_file() {
                return Err(
                    "the local models are not downloaded: run `docs: download models` in SpecWeave"
                        .to_string(),
                );
            }
            self.state = match LlamaServer::start(&executable, &model) {
                Ok(server) => ServiceState::Running(server),
                Err(error) => {
                    ServiceState::Failed(format!("the local reranker could not start: {error:#}"))
                }
            };
        }
        match &mut self.state {
            ServiceState::Running(server) => Ok(server),
            ServiceState::Failed(reason) => Err(reason.clone()),
            ServiceState::Idle => unreachable!("an idle service is started above"),
        }
    }
}

fn free_port() -> Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("finding a free port")?;
    Ok(listener.local_addr()?.port())
}

/// One HTTP/1.1 request to the server on localhost; returns the status and the JSON body.
fn request(
    port: u16,
    api_key: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<(u16, Value)> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, REQUEST_TIMEOUT)?;
    stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
    stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {api_key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    parse_response(&response)
}

fn parse_response(response: &[u8]) -> Result<(u16, Value)> {
    let text = std::str::from_utf8(response).context("the response is not UTF-8")?;
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow!("incomplete HTTP response"))?;
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| anyhow!("malformed HTTP status line"))?;
    if lines.any(|line| {
        let line = line.to_ascii_lowercase();
        line.starts_with("transfer-encoding:") && line.contains("chunked")
    }) {
        bail!("chunked HTTP responses are not supported");
    }
    let body = if body.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).context("the response is not JSON")?
    };
    Ok((status, body))
}

/// The score of each document from a `/v1/rerank` response, in the order of the documents.
fn rerank_scores(response: &Value, documents: usize) -> Result<Vec<f32>> {
    let mut scores = vec![None; documents];
    let results = response["results"]
        .as_array()
        .ok_or_else(|| anyhow!("the rerank response has no results"))?;
    for result in results {
        let index = result["index"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .filter(|index| *index < documents)
            .ok_or_else(|| anyhow!("a rerank result has no valid index"))?;
        let score = result["relevance_score"]
            .as_f64()
            .ok_or_else(|| anyhow!("a rerank result has no score"))?;
        // Precision is irrelevant: the scores only order the documents.
        scores[index] = Some(score as f32);
    }
    scores
        .into_iter()
        .map(|score| score.ok_or_else(|| anyhow!("the rerank response misses a document")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_are_parsed() {
        let response = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}";
        assert_eq!(
            parse_response(response).expect("response"),
            (200, json!({ "status": "ok" }))
        );
        let loading = b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(
            parse_response(loading).expect("response"),
            (503, Value::Null)
        );
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n";
        assert!(parse_response(chunked).is_err());
    }

    #[test]
    fn scores_follow_the_order_of_the_documents() {
        let response = json!({ "results": [
            { "index": 1, "relevance_score": 0.9 },
            { "index": 0, "relevance_score": 0.1 },
        ] });
        assert_eq!(rerank_scores(&response, 2).expect("scores"), vec![0.1, 0.9]);
        assert!(rerank_scores(&response, 3).is_err());
        assert!(
            rerank_scores(
                &json!({ "results": [{ "index": 5, "relevance_score": 1.0 }] }),
                2
            )
            .is_err()
        );
    }

    #[test]
    fn requests_reach_a_server_on_localhost() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("listener");
        let port = listener.local_addr().expect("address").port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let text = String::from_utf8_lossy(&request);
                if text.contains("\r\n\r\n") && text.ends_with('}') {
                    break;
                }
                let read = stream.read(&mut buffer).expect("request");
                request.extend_from_slice(&buffer[..read]);
            }
            let body = "{\"results\":[{\"index\":0,\"relevance_score\":0.5}]}";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .expect("response");
            String::from_utf8(request).expect("UTF-8")
        });
        let (status, body) = request(
            port,
            "key",
            "POST",
            "/v1/rerank",
            Some(&json!({ "query": "q", "documents": ["a"] })),
        )
        .expect("request");
        assert_eq!(
            (status, rerank_scores(&body, 1).expect("scores")),
            (200, vec![0.5])
        );
        let sent = server.join().expect("server");
        assert!(sent.starts_with("POST /v1/rerank HTTP/1.1\r\n"));
        assert!(sent.contains("Authorization: Bearer key\r\n"));
    }

    /// Runs the real `llama-server` with the reranker model, from the folder that
    /// `docs: download models` fills, named by `SPECWEAVE_MODELS`.
    #[test]
    #[ignore = "needs the models downloaded by `docs: download models`, in SPECWEAVE_MODELS"]
    fn the_real_reranker_puts_the_answer_first() {
        let models = PathBuf::from(std::env::var("SPECWEAVE_MODELS").expect("SPECWEAVE_MODELS"));
        let mut service = RerankService::new(models);
        let reranker = service.reranker().expect("reranker");
        let documents = [
            "7.8.5 Sync Message\nTable 7-67. SYNC Message Structure\nOffset in Bytes Length in Bytes Fields 0 34 Message Header (as listed in Table 7-66).",
            "12.11.1 Microcode Update\nTable 12-7. Microcode Update Field Definitions\nLoader Revision 20 4 Version number of the loader program needed to correctly load this update.",
            "4.5 Extension Headers\nHeader Specific Data Variable-length field. Fields specific to the extension header.",
        ]
        .map(String::from);
        let scores = reranker
            .scores(
                "what are the fields of the Intel microcode update header?",
                &documents,
            )
            .expect("scores");
        assert!(scores[1] > scores[0] && scores[1] > scores[2], "{scores:?}");
    }

    #[test]
    fn missing_models_are_explained() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let mut service = RerankService::new(directory.path().to_path_buf());
        assert_eq!(
            service.reranker().err(),
            Some(
                "the local models are not downloaded: run `docs: download models` in SpecWeave"
                    .to_string()
            )
        );
    }
}
