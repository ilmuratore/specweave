# A7 AI Contract

## Provider-neutral operations

Provider clients expose protocol capability probing, model listing, batch embeddings, and cancellation-aware generation streaming. A successful model-list request does not verify that a model can actually embed or generate; `model_operations_verified` remains false until the operation is exercised. Requests carry model IDs, generation settings, context budget, namespace filters, and per-operation remote disclosure authorization. Responses carry provider/model identity and typed errors; secrets are never serialized or formatted for logs.

## Endpoint and privacy rules

- Local default is Ollama loopback; a generic OpenAI-compatible endpoint may also target a local loopback server.
- Non-loopback content transmission is allowed only over HTTPS and only when the caller provides explicit consent for that operation.
- Persisted settings contain endpoint/model/configuration only. API tokens are ephemeral process-memory values and are never serialized; the desktop pane currently provides no credential-entry workflow, so authenticated cloud use is not verified.
- No default cloud endpoint, automatic model download, telemetry, tools, or code execution.

## Typed outcomes

Provider discovery distinguishes `AVAILABLE`, `UNREACHABLE`, `MODEL_MISSING`, `UNSUPPORTED_CAPABILITY`, `INVALID_CONFIGURATION`, `CANCELLED`, and `REMOTE_CONSENT_REQUIRED`. Missing capabilities are not inferred from a successful HTTP response.

Streaming and embedding operations check cancellation between reads/batches. HTTP connect/overall timeouts and response size bounds apply. Provider error bodies are truncated and secrets redacted before returning to the UI.
