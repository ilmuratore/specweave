use serde::{Deserialize, Serialize};
use std::{
    fmt,
    io::{BufRead, BufReader, Read},
    net::IpAddr,
    time::Duration,
};
use studio_core::CancellationToken;

const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const MAX_EMBEDDING_INPUTS: usize = 256;
const MAX_EMBEDDING_DIMENSIONS: usize = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Ollama,
    OpenAiCompatible,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub kind: ProviderKind,
    pub endpoint: String,
    pub generation_model: String,
    pub embedding_model: String,
    #[serde(default = "default_model_version")]
    pub embedding_model_version: String,
    pub context_window: u32,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub timeout_seconds: u64,
    pub embedding_batch_size: u16,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            id: "local-ollama".into(),
            kind: ProviderKind::Ollama,
            endpoint: "http://127.0.0.1:11434/".into(),
            generation_model: String::new(),
            embedding_model: String::new(),
            embedding_model_version: default_model_version(),
            context_window: 8192,
            temperature: 0.2,
            max_output_tokens: 1024,
            timeout_seconds: 120,
            embedding_batch_size: 16,
        }
    }
}

fn default_model_version() -> String {
    "unverified".into()
}

impl ProviderConfig {
    pub fn validate(&self) -> Result<reqwest::Url, AiError> {
        if self.id.trim().is_empty()
            || self.endpoint.len() > 2048
            || self.context_window == 0
            || self.context_window > 2_000_000
            || !self.temperature.is_finite()
            || !(0.0..=2.0).contains(&self.temperature)
            || self.max_output_tokens == 0
            || self.max_output_tokens > self.context_window
            || !(1..=600).contains(&self.timeout_seconds)
            || !(1..=256).contains(&self.embedding_batch_size)
            || self.embedding_model_version.trim().is_empty()
            || self.embedding_model_version.len() > 256
        {
            return Err(AiError::InvalidConfiguration(
                "provider settings are outside supported bounds".into(),
            ));
        }
        let url = reqwest::Url::parse(&self.endpoint)
            .map_err(|_| AiError::InvalidConfiguration("endpoint URL is invalid".into()))?;
        if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
            return Err(AiError::InvalidConfiguration(
                "endpoint must not include credentials or a fragment".into(),
            ));
        }
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(AiError::InvalidConfiguration(
                "endpoint must use HTTP or HTTPS".into(),
            ));
        }
        if url.scheme() == "http" && !is_loopback_host(url.host_str().unwrap_or_default()) {
            return Err(AiError::InvalidConfiguration(
                "non-loopback providers require HTTPS".into(),
            ));
        }
        Ok(url)
    }
}

#[derive(Clone)]
pub struct EphemeralApiToken(String);

impl EphemeralApiToken {
    pub fn new(value: impl Into<String>) -> Result<Self, AiError> {
        let value = value.into();
        if value.trim().is_empty() || value.len() > 8192 || value.contains(['\r', '\n']) {
            return Err(AiError::InvalidConfiguration(
                "API token is empty or invalid".into(),
            ));
        }
        Ok(Self(value))
    }
}

impl fmt::Debug for EphemeralApiToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("EphemeralApiToken([REDACTED])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisclosureAuthorization {
    LocalOnly,
    ExplicitRemoteConsent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelDescriptor {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    pub generation: bool,
    pub embeddings: bool,
    pub streaming: bool,
    /// Model listing does not prove that the configured models implement each operation.
    pub model_operations_verified: bool,
    pub listed_models: Vec<ModelDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    InvalidConfiguration(String),
    Unreachable(String),
    ModelMissing(String),
    UnsupportedCapability(String),
    RemoteConsentRequired,
    HttpStatus(u16, String),
    InvalidResponse(String),
    Cancelled,
    DimensionMismatch { expected: usize, actual: usize },
    Storage(String),
}

impl fmt::Display for AiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfiguration(message) => {
                write!(formatter, "Invalid AI provider configuration: {message}")
            }
            Self::Unreachable(message) => {
                write!(formatter, "AI provider is unreachable: {message}")
            }
            Self::ModelMissing(model) => write!(formatter, "AI model is unavailable: {model}"),
            Self::UnsupportedCapability(capability) => {
                write!(formatter, "AI provider does not support: {capability}")
            }
            Self::RemoteConsentRequired => formatter.write_str(
                "Explicit consent is required before sending local context to a remote provider.",
            ),
            Self::HttpStatus(status, detail) => {
                write!(formatter, "AI provider returned HTTP {status}: {detail}")
            }
            Self::InvalidResponse(message) => {
                write!(formatter, "Invalid AI provider response: {message}")
            }
            Self::Cancelled => formatter.write_str("AI operation cancelled"),
            Self::DimensionMismatch { expected, actual } => write!(
                formatter,
                "Embedding dimension mismatch: expected {expected}, received {actual}"
            ),
            Self::Storage(message) => write!(formatter, "AI vector store error: {message}"),
        }
    }
}

impl std::error::Error for AiError {}

pub trait EmbeddingProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn model_id(&self) -> &str;
    fn model_version(&self) -> &str;
    fn context_window(&self) -> u32;
    fn max_batch_size(&self) -> usize {
        256
    }
    fn embed_batch(
        &self,
        texts: &[String],
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, AiError>;
}

pub trait GenerationProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn model_id(&self) -> &str;
    fn context_window(&self) -> u32;
    fn generate_stream(
        &self,
        system: &str,
        user: &str,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), AiError>;
}

pub struct ProviderClient {
    config: ProviderConfig,
    token: Option<EphemeralApiToken>,
    client: reqwest::blocking::Client,
}

impl ProviderClient {
    pub fn new(config: ProviderConfig, token: Option<EphemeralApiToken>) -> Result<Self, AiError> {
        let endpoint = config.validate()?;
        let timeout = Duration::from_secs(config.timeout_seconds);
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| AiError::InvalidConfiguration(error.to_string()))?;
        if !is_loopback_host(endpoint.host_str().unwrap_or_default())
            && token.is_none()
            && config.kind == ProviderKind::OpenAiCompatible
        {
            // Some self-hosted HTTPS endpoints intentionally require no authentication.
            // Per-operation consent remains mandatory regardless.
        }
        Ok(Self {
            config,
            token,
            client,
        })
    }

    pub fn test_connection(&self) -> Result<ProviderCapabilities, AiError> {
        let url = self.endpoint_for(match self.config.kind {
            ProviderKind::Ollama => "api/tags",
            ProviderKind::OpenAiCompatible => "v1/models",
        })?;
        let response = self
            .client
            .get(url)
            .send()
            .map_err(|error| AiError::Unreachable(error.to_string()))?;
        let status = response.status();
        let body = read_bounded(response)?;
        if !status.is_success() {
            return Err(AiError::HttpStatus(
                status.as_u16(),
                bounded_error_body(&body),
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| AiError::InvalidResponse(error.to_string()))?;
        let entries = value
            .get("models")
            .or_else(|| value.get("data"))
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| AiError::InvalidResponse("model list is absent".into()))?;
        let listed_models: Vec<ModelDescriptor> = entries
            .iter()
            .filter_map(|entry| {
                let id = entry
                    .get("name")
                    .or_else(|| entry.get("id"))?
                    .as_str()?
                    .to_owned();
                let digest = if self.config.kind == ProviderKind::Ollama {
                    entry
                        .get("digest")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                } else {
                    None
                };
                Some(ModelDescriptor {
                    display_name: id.clone(),
                    id,
                    digest,
                })
            })
            .collect();
        for configured in [&self.config.generation_model, &self.config.embedding_model] {
            if !configured.is_empty()
                && !listed_models
                    .iter()
                    .any(|model: &ModelDescriptor| model.id == *configured)
            {
                return Err(AiError::ModelMissing(configured.clone()));
            }
        }
        Ok(ProviderCapabilities {
            generation: true,
            embeddings: true,
            streaming: true,
            model_operations_verified: false,
            listed_models,
        })
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    pub fn embed_batch(
        &self,
        texts: &[String],
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, AiError> {
        if texts.is_empty()
            || texts.len() > usize::from(self.config.embedding_batch_size).min(MAX_EMBEDDING_INPUTS)
        {
            return Err(AiError::InvalidConfiguration(
                "embedding batch is empty or exceeds configured size".into(),
            ));
        }
        if texts
            .iter()
            .fold(0usize, |total, text| total.saturating_add(text.len()))
            > MAX_REQUEST_BYTES
        {
            return Err(AiError::InvalidConfiguration(
                "embedding batch exceeds the 16 MiB input budget".into(),
            ));
        }
        self.authorize_content(authorization)?;
        check_cancel(cancellation)?;
        let url = self.endpoint_for(match self.config.kind {
            ProviderKind::Ollama => "api/embed",
            ProviderKind::OpenAiCompatible => "v1/embeddings",
        })?;
        let model = self.config.embedding_model.as_str();
        if model.is_empty() {
            return Err(AiError::InvalidConfiguration(
                "embedding model is not selected".into(),
            ));
        }
        let payload = match self.config.kind {
            ProviderKind::Ollama => serde_json::json!({"model": model, "input": texts}),
            ProviderKind::OpenAiCompatible => serde_json::json!({"model": model, "input": texts}),
        };
        let response = self
            .authorized_request(self.client.post(url), authorization)
            .json(&payload)
            .send()
            .map_err(|error| AiError::Unreachable(error.to_string()))?;
        let status = response.status();
        let body = read_bounded(response)?;
        if !status.is_success() {
            return Err(AiError::HttpStatus(
                status.as_u16(),
                bounded_error_body(&body),
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| AiError::InvalidResponse(error.to_string()))?;
        let vectors = match self.config.kind {
            ProviderKind::Ollama => value.get("embeddings"),
            ProviderKind::OpenAiCompatible => value.get("data"),
        }
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| AiError::InvalidResponse("embedding vectors are absent".into()))?;
        if vectors.len() != texts.len() {
            return Err(AiError::InvalidResponse(
                "provider returned a different number of vectors than inputs".into(),
            ));
        }
        vectors
            .iter()
            .map(|entry| {
                let vector = match self.config.kind {
                    ProviderKind::Ollama => entry,
                    ProviderKind::OpenAiCompatible => entry.get("embedding").unwrap_or(entry),
                }
                .as_array()
                .ok_or_else(|| {
                    AiError::InvalidResponse("embedding vector has invalid shape".into())
                })?;
                if vector.is_empty() || vector.len() > MAX_EMBEDDING_DIMENSIONS {
                    return Err(AiError::InvalidResponse(
                        "embedding dimension is out of bounds".into(),
                    ));
                }
                let values = vector
                    .iter()
                    .map(|value| {
                        value
                            .as_f64()
                            .filter(|value| value.is_finite())
                            .map(|value| value as f32)
                            .filter(|value| value.is_finite())
                            .ok_or_else(|| {
                                AiError::InvalidResponse(
                                    "embedding contains a non-finite value".into(),
                                )
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(values)
            })
            .collect()
    }

    /// Performs an explicit, bounded model capability probe. No probe runs during application
    /// startup or model listing.
    pub fn probe_embedding_dimension(
        &self,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
    ) -> Result<usize, AiError> {
        let vectors = self.embed_batch(
            &["SpecWeave embedding capability probe".into()],
            authorization,
            cancellation,
        )?;
        let vector = vectors
            .first()
            .ok_or_else(|| AiError::InvalidResponse("embedding probe returned no vector".into()))?;
        if vector.is_empty() || vector.iter().any(|value| !value.is_finite()) {
            return Err(AiError::InvalidResponse(
                "embedding probe returned an empty or non-finite vector".into(),
            ));
        }
        Ok(vector.len())
    }

    pub fn generate_stream(
        &self,
        system: &str,
        user: &str,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
        mut on_text: impl FnMut(&str),
    ) -> Result<(), AiError> {
        if system.len().saturating_add(user.len()) > MAX_REQUEST_BYTES {
            return Err(AiError::InvalidConfiguration(
                "generation prompt exceeds 16 MiB".into(),
            ));
        }
        self.authorize_content(authorization)?;
        check_cancel(cancellation)?;
        if self.config.generation_model.is_empty() {
            return Err(AiError::InvalidConfiguration(
                "generation model is not selected".into(),
            ));
        }
        let url = self.endpoint_for(match self.config.kind {
            ProviderKind::Ollama => "api/chat",
            ProviderKind::OpenAiCompatible => "v1/chat/completions",
        })?;
        let payload = match self.config.kind {
            ProviderKind::Ollama => serde_json::json!({
                "model": self.config.generation_model,
                "stream": true,
                "messages": [{"role":"system","content":system},{"role":"user","content":user}],
                "options": {"temperature":self.config.temperature,"num_predict":self.config.max_output_tokens,"num_ctx":self.config.context_window}
            }),
            ProviderKind::OpenAiCompatible => serde_json::json!({
                "model": self.config.generation_model,
                "stream": true,
                "temperature": self.config.temperature,
                "max_tokens": self.config.max_output_tokens,
                "messages": [{"role":"system","content":system},{"role":"user","content":user}]
            }),
        };
        let response = self
            .authorized_request(self.client.post(url), authorization)
            .json(&payload)
            .send()
            .map_err(|error| AiError::Unreachable(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let body = read_bounded(response)?;
            return Err(AiError::HttpStatus(
                status.as_u16(),
                bounded_error_body(&body),
            ));
        }
        let reader = BufReader::new(response.take(MAX_RESPONSE_BYTES));
        for line in reader.lines() {
            check_cancel(cancellation)?;
            let line = line.map_err(|error| AiError::InvalidResponse(error.to_string()))?;
            if line.len() > 1024 * 1024 {
                return Err(AiError::InvalidResponse("stream line exceeds 1 MiB".into()));
            }
            let data = match self.config.kind {
                ProviderKind::Ollama => line.as_str(),
                ProviderKind::OpenAiCompatible => {
                    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                        continue;
                    };
                    if data == "[DONE]" {
                        break;
                    }
                    data
                }
            };
            if data.is_empty() {
                continue;
            }
            let value: serde_json::Value = serde_json::from_str(data)
                .map_err(|error| AiError::InvalidResponse(error.to_string()))?;
            let text = match self.config.kind {
                ProviderKind::Ollama => value
                    .pointer("/message/content")
                    .and_then(serde_json::Value::as_str),
                ProviderKind::OpenAiCompatible => value
                    .pointer("/choices/0/delta/content")
                    .and_then(serde_json::Value::as_str),
            };
            if let Some(text) = text {
                on_text(text);
            }
            if self.config.kind == ProviderKind::Ollama
                && value.get("done").and_then(serde_json::Value::as_bool) == Some(true)
            {
                break;
            }
        }
        Ok(())
    }

    fn authorize_content(&self, authorization: DisclosureAuthorization) -> Result<(), AiError> {
        let url = self.config.validate()?;
        if !is_loopback_host(url.host_str().unwrap_or_default())
            && authorization != DisclosureAuthorization::ExplicitRemoteConsent
        {
            return Err(AiError::RemoteConsentRequired);
        }
        Ok(())
    }

    fn endpoint_for(&self, path: &str) -> Result<reqwest::Url, AiError> {
        let mut endpoint = self.config.validate()?;
        if !endpoint.path().ends_with('/') {
            let new_path = format!("{}/", endpoint.path());
            endpoint.set_path(&new_path);
        }
        endpoint
            .join(path)
            .map_err(|_| AiError::InvalidConfiguration("provider endpoint path is invalid".into()))
    }

    fn authorized_request(
        &self,
        mut request: reqwest::blocking::RequestBuilder,
        authorization: DisclosureAuthorization,
    ) -> reqwest::blocking::RequestBuilder {
        if let Some(token) = &self.token {
            request = request.bearer_auth(&token.0);
        }
        let _ = authorization;
        request
    }
}

impl EmbeddingProvider for ProviderClient {
    fn provider_id(&self) -> &str {
        &self.config.id
    }
    fn model_id(&self) -> &str {
        &self.config.embedding_model
    }
    fn model_version(&self) -> &str {
        &self.config.embedding_model_version
    }
    fn context_window(&self) -> u32 {
        self.config.context_window
    }

    fn max_batch_size(&self) -> usize {
        usize::from(self.config.embedding_batch_size).min(MAX_EMBEDDING_INPUTS)
    }
    fn embed_batch(
        &self,
        texts: &[String],
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, AiError> {
        ProviderClient::embed_batch(self, texts, authorization, cancellation)
    }
}

impl GenerationProvider for ProviderClient {
    fn provider_id(&self) -> &str {
        &self.config.id
    }
    fn model_id(&self) -> &str {
        &self.config.generation_model
    }
    fn context_window(&self) -> u32 {
        self.config.context_window
    }
    fn generate_stream(
        &self,
        system: &str,
        user: &str,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        ProviderClient::generate_stream(self, system, user, authorization, cancellation, on_text)
    }
}

fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

fn check_cancel(cancellation: &CancellationToken) -> Result<(), AiError> {
    if cancellation.is_cancelled() {
        Err(AiError::Cancelled)
    } else {
        Ok(())
    }
}

fn read_bounded(response: reqwest::blocking::Response) -> Result<Vec<u8>, AiError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES)
    {
        return Err(AiError::InvalidResponse(
            "provider response exceeds 16 MiB".into(),
        ));
    }
    let mut body = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|error| AiError::Unreachable(error.to_string()))?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(AiError::InvalidResponse(
            "provider response exceeds 16 MiB".into(),
        ));
    }
    Ok(body)
}

fn bounded_error_body(body: &[u8]) -> String {
    String::from_utf8_lossy(&body[..body.len().min(1024)]).replace(['\r', '\n'], " ")
}
