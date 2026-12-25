//! The local models of `docs_extract`: `llama-server` from the official llama.cpp release, run
//! as child processes on localhost, one with the Qwen3 reranker and one with the Qwen3
//! embedding model. They only find and order paragraphs; the text returned to agents always
//! comes from the index.

use std::{
    io::{Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::{Index, Meaning, VectorSet, tools::ExtractHelp};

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

/// Qwen3-Embedding-0.6B (Apache-2.0) in GGUF, published by Qwen.
pub const EMBEDDER: Download = Download {
    url: "https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF/resolve/370f27d7550e0def9b39c1f16d3fbaa13aa67728/Qwen3-Embedding-0.6B-Q8_0.gguf",
    sha256: "06507c7b42688469c4e7298b0a1e16deff06caf291cf0a5b278c308249c3e439",
    file: "Qwen3-Embedding-0.6B-Q8_0.gguf",
};

/// The dimensions kept of each embedding: the model is trained so that its first dimensions
/// carry most of the meaning.
pub const VECTOR_DIMENSIONS: usize = 256;

/// What Qwen3-Embedding is told before a query; paragraphs are embedded as they are.
const QUERY_INSTRUCTION: &str = "Instruct: Given a question about hardware, firmware or a \
specification, retrieve the manual paragraphs that answer it\nQuery:";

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

/// Turns texts into embeddings, in the order of the texts.
pub trait Embed {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}

/// The text embedded for a query.
pub fn query_text(question: &str) -> String {
    format!("{QUERY_INSTRUCTION}{question}")
}

/// An embedding cut to [`VECTOR_DIMENSIONS`], normalized again and stored as bytes from -127
/// to 127: one byte per dimension, and dot products in integers.
pub fn quantize(embedding: &[f32]) -> Result<Vec<i8>> {
    let kept = embedding
        .get(..VECTOR_DIMENSIONS)
        .ok_or_else(|| anyhow!("an embedding has {} dimensions", embedding.len()))?;
    let norm = kept.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm == 0. || !norm.is_finite() {
        bail!("an embedding has no direction");
    }
    // The values lie in [-127, 127] after normalization, so the conversion cannot overflow.
    Ok(kept
        .iter()
        .map(|value| (value / norm * 127.).round() as i8)
        .collect())
}

/// Which model a `llama-server` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Rerank,
    Embed,
}

impl Role {
    fn model(self) -> &'static Download {
        match self {
            Role::Rerank => &RERANKER,
            Role::Embed => &EMBEDDER,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Role::Rerank => "the local reranker",
            Role::Embed => "the local embedding model",
        }
    }
}

/// The longest text sent to a model, in characters: the server slots share one context, and the
/// start of a paragraph says what it is about.
const MAX_DOCUMENT_CHARACTERS: usize = 1_800;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
/// Long enough for 120 candidates on a processor without a usable graphics card.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// `llama-server` with one model, killed when dropped.
pub struct LlamaServer {
    child: util::process::Child,
    port: u16,
    api_key: String,
    /// Why the server stopped answering; a broken server is not used again.
    broken: Option<String>,
}

impl LlamaServer {
    pub fn start(executable: &Path, model: &Path, role: Role) -> Result<Self> {
        let port = free_port()?;
        let api_key = uuid::Uuid::new_v4().simple().to_string();
        let mut command = Command::new(executable);
        command
            .arg("--model")
            .arg(model)
            .args(match role {
                Role::Rerank => &["--reranking"][..],
                Role::Embed => &["--embeddings", "--pooling", "last"][..],
            })
            .args(["--no-webui", "--host", "127.0.0.1"])
            // Only the first device, the discrete card: a second one, such as the graphics of
            // the processor, would slow every layer placed on it.
            .args(["--split-mode", "none", "--main-gpu", "0"])
            .args(["--port", &port.to_string()])
            .args(["--n-gpu-layers", "999"])
            // Paragraphs are short: 32 slots fill each batch with about 2,048 tokens, which the
            // graphics card processes several times faster per token than a few paragraphs at
            // once. The slots share one context of 8,192 tokens, so memory stays as with one.
            .args(["--parallel", "32", "--kv-unified", "--ctx-size", "8192"])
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

impl Embed for LlamaServer {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let inputs: Vec<&str> = texts
            .iter()
            .map(
                |text| match text.char_indices().nth(MAX_DOCUMENT_CHARACTERS) {
                    Some((cut, _)) => &text[..cut],
                    None => text.as_str(),
                },
            )
            .collect();
        let body = json!({ "input": inputs });
        let embeddings = request(
            self.port,
            &self.api_key,
            "POST",
            "/v1/embeddings",
            Some(&body),
        )
        .and_then(|(status, response)| {
            if status != 200 {
                bail!("llama-server answered {status}: {response}");
            }
            embeddings(&response, inputs.len())
        });
        if let Err(error) = &embeddings {
            self.broken = Some(format!("{error:#}"));
        }
        embeddings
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

/// The local models of a process: each `llama-server` starts on the first request and stays
/// for the life of the process.
pub struct LocalModels {
    models: PathBuf,
    reranker: Slot,
    embedder: Slot,
    /// The vectors of the index, read on the first search by meaning and again when they change.
    vectors: VectorSet,
}

struct Slot {
    role: Role,
    state: SlotState,
}

enum SlotState {
    Idle,
    Running(LlamaServer),
    Failed(String),
}

/// What `LocalModels` says when the models are not in the models folder.
pub const MODELS_MISSING: &str =
    "the local models are not downloaded: run `docs: download models` in SpecWeave";

impl LocalModels {
    pub fn new(models: PathBuf) -> Self {
        Self {
            models,
            reranker: Slot {
                role: Role::Rerank,
                state: SlotState::Idle,
            },
            embedder: Slot {
                role: Role::Embed,
                state: SlotState::Idle,
            },
            vectors: VectorSet::default(),
        }
    }

    /// What helps one `docs_extract` on `index` for `question`: the reranker, and the
    /// question as a vector with the vectors of the paragraphs, or why each is missing.
    pub fn help(&mut self, index: &Index, question: &str) -> ExtractHelp<'_> {
        let reranker = self
            .reranker
            .server(&self.models)
            .map(|server| server as &mut dyn Rerank);
        let meaning = meaning(
            &self.models,
            &mut self.embedder,
            &mut self.vectors,
            index,
            question,
        );
        ExtractHelp { reranker, meaning }
    }

    pub fn reranker(&mut self) -> std::result::Result<&mut dyn Rerank, String> {
        self.reranker
            .server(&self.models)
            .map(|server| server as &mut dyn Rerank)
    }

    pub fn embedder(&mut self) -> std::result::Result<&mut dyn Embed, String> {
        self.embedder
            .server(&self.models)
            .map(|server| server as &mut dyn Embed)
    }
}

/// The question as a vector, with the vectors of the paragraphs, once every paragraph has one;
/// until then, why the search by meaning is not available.
fn meaning<'a>(
    models: &Path,
    embedder: &mut Slot,
    vectors: &'a mut VectorSet,
    index: &Index,
    question: &str,
) -> std::result::Result<Meaning<'a>, String> {
    if !embedder.files_present(models) {
        return Err(MODELS_MISSING.to_string());
    }
    let progress = index
        .vector_progress(EMBEDDER.sha256)
        .map_err(|error| format!("{error:#}"))?;
    if progress.total == 0 || progress.done < progress.total {
        return Err(format!(
            "SpecWeave has processed {} of {} paragraphs for it",
            progress.done, progress.total
        ));
    }
    let embedding = embedder
        .server(models)?
        .embed(&[query_text(question)])
        .map_err(|error| format!("{} failed: {error:#}", Role::Embed.name()))?
        .pop()
        .ok_or_else(|| "the local embedding model returned no vector".to_string())?;
    let query = quantize(&embedding).map_err(|error| format!("{error:#}"))?;
    let reloaded = index
        .load_vectors(EMBEDDER.sha256, Some(vectors.key()))
        .map_err(|error| format!("{error:#}"))?;
    if let Some(reloaded) = reloaded {
        *vectors = reloaded;
    }
    Ok(Meaning {
        vectors: &*vectors,
        query,
    })
}

impl Slot {
    fn files_present(&self, models: &Path) -> bool {
        llama_server_executable(models).is_file() && models.join(self.role.model().file).is_file()
    }

    /// The running server, or why there is none. Missing models are checked on every call, so
    /// a download takes effect without a restart; a server that failed is not started again.
    fn server(&mut self, models: &Path) -> std::result::Result<&mut LlamaServer, String> {
        if let SlotState::Running(server) = &mut self.state
            && let Some(reason) = server.broken()
        {
            self.state = SlotState::Failed(format!("{} stopped: {reason}", self.role.name()));
        }
        if matches!(self.state, SlotState::Idle) {
            if !self.files_present(models) {
                return Err(MODELS_MISSING.to_string());
            }
            let model = models.join(self.role.model().file);
            self.state =
                match LlamaServer::start(&llama_server_executable(models), &model, self.role) {
                    Ok(server) => SlotState::Running(server),
                    Err(error) => SlotState::Failed(format!(
                        "{} could not start: {error:#}",
                        self.role.name()
                    )),
                };
        }
        match &mut self.state {
            SlotState::Running(server) => Ok(server),
            SlotState::Failed(reason) => Err(reason.clone()),
            SlotState::Idle => unreachable!("an idle slot is started above"),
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
    stream.read_to_end(&mut response).map_err(|error| {
        // A read timeout shows as "would block" on some systems and "timed out" on others.
        if matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ) {
            anyhow!(
                "llama-server did not answer within {} s",
                REQUEST_TIMEOUT.as_secs()
            )
        } else {
            anyhow::Error::from(error)
        }
    })?;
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

/// The embedding of each text from a `/v1/embeddings` response, in the order of the texts.
fn embeddings(response: &Value, texts: usize) -> Result<Vec<Vec<f32>>> {
    let mut embeddings = vec![None; texts];
    let data = response["data"]
        .as_array()
        .ok_or_else(|| anyhow!("the embeddings response has no data"))?;
    for item in data {
        let index = item["index"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .filter(|index| *index < texts)
            .ok_or_else(|| anyhow!("an embedding has no valid index"))?;
        let values = item["embedding"]
            .as_array()
            .ok_or_else(|| anyhow!("an embedding has no values"))?;
        // Precision is irrelevant: the values are cut to one byte.
        let embedding = values
            .iter()
            .map(|value| value.as_f64().map(|value| value as f32))
            .collect::<Option<Vec<f32>>>()
            .ok_or_else(|| anyhow!("an embedding has a value that is not a number"))?;
        embeddings[index] = Some(embedding);
    }
    embeddings
        .into_iter()
        .map(|embedding| embedding.ok_or_else(|| anyhow!("the embeddings response misses a text")))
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
        let mut models = LocalModels::new(models);
        let reranker = models.reranker().expect("reranker");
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

    /// Runs the real `llama-server` with the embedding model: a question in Italian lands
    /// nearest to the English paragraph that answers it.
    #[test]
    #[ignore = "needs the models downloaded by `docs: download models`, in SPECWEAVE_MODELS"]
    fn the_real_embeddings_cross_languages() {
        let models = PathBuf::from(std::env::var("SPECWEAVE_MODELS").expect("SPECWEAVE_MODELS"));
        let mut models = LocalModels::new(models);
        let embedder = models.embedder().expect("embedder");
        let texts = [
            query_text("quali sono i campi dell'intestazione dell'aggiornamento del microcodice?"),
            "12.11.1 Microcode Update\nThe header is 48 bytes. The first 4 bytes of the header contain the header version.".to_string(),
            "4.5 Extension Headers\nHeader Specific Data Variable-length field. Fields specific to the extension header.".to_string(),
        ];
        let vectors: Vec<Vec<i8>> = embedder
            .embed(&texts)
            .expect("embeddings")
            .iter()
            .map(|embedding| quantize(embedding).expect("vector"))
            .collect();
        let dot = |a: &[i8], b: &[i8]| -> i32 {
            a.iter()
                .zip(b)
                .map(|(a, b)| i32::from(*a) * i32::from(*b))
                .sum()
        };
        let (microcode, ipv6) = (dot(&vectors[0], &vectors[1]), dot(&vectors[0], &vectors[2]));
        assert!(microcode > ipv6, "microcode {microcode}, IPv6 {ipv6}");
    }

    #[test]
    fn missing_models_are_explained() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let mut models = LocalModels::new(directory.path().to_path_buf());
        assert_eq!(models.reranker().err(), Some(MODELS_MISSING.to_string()));
        assert_eq!(models.embedder().err(), Some(MODELS_MISSING.to_string()));
    }

    #[test]
    fn embeddings_are_cut_normalized_and_quantized() {
        let mut embedding = vec![0.; 1024];
        embedding[0] = 3.;
        embedding[1] = -4.;
        embedding[300] = 100.;
        let vector = quantize(&embedding).expect("vector");
        assert_eq!(vector.len(), VECTOR_DIMENSIONS);
        assert_eq!((vector[0], vector[1], vector[2]), (76, -102, 0));
        assert!(quantize(&[1.; 10]).is_err());
        assert!(quantize(&[0.; 1024]).is_err());
    }

    #[test]
    fn embeddings_follow_the_order_of_the_texts() {
        let response = json!({ "data": [
            { "index": 1, "embedding": [0.5, 0.25] },
            { "index": 0, "embedding": [1.0, 0.0] },
        ] });
        assert_eq!(
            embeddings(&response, 2).expect("embeddings"),
            vec![vec![1.0, 0.0], vec![0.5, 0.25]]
        );
        assert!(embeddings(&response, 3).is_err());
    }
}
