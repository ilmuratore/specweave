//! An MCP server, over stdio, with the documentation tools of SpecWeave. External agents
//! (Claude Agent, Codex) start it as a child process; it reads the index that SpecWeave keeps.

use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Mutex};

use specweave_docs::{Index, llm::LocalModels, tools};

const SERVER_NAME: &str = "specweave-docs";
/// Protocol versions this server speaks, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "Documentation library of Torven: vendor manuals and specifications \
and Torven's own documentation. Use it instead of searching the web. For technical details ask \
docs_extract first: it returns the matching paragraphs copied exactly, whole tables included. \
docs_search finds pages by words and returns snippets: before stating values, offsets, bits or \
sequences from a snippet, read the whole page with docs_read_page, and the next page when a \
table or section continues. Quote the citations of what you use. The prompt `torven` holds the \
full working rules of the project.";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

pub struct Server {
    index: Index,
    /// Started on the first `docs_extract` and kept for the session.
    models: Mutex<LocalModels>,
}

#[derive(Deserialize)]
struct Request {
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
struct CallParams {
    name: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
struct GetPromptParams {
    name: String,
}

#[derive(Deserialize)]
struct ExtractArguments {
    question: String,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct SearchArguments {
    query: String,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct ReadPageArguments {
    id: String,
    page: u32,
}

impl Server {
    /// `models` is the folder that `docs: download models` fills in SpecWeave.
    pub fn new(index: Index, models: PathBuf) -> Self {
        Self {
            index,
            models: Mutex::new(LocalModels::new(models)),
        }
    }

    /// Handles one JSON-RPC message and returns the response, or nothing for notifications.
    pub fn handle(&self, message: &str) -> Option<Value> {
        let value: Value = match serde_json::from_str(message) {
            Ok(value) => value,
            Err(error) => {
                return Some(error_response(Value::Null, PARSE_ERROR, &error.to_string()));
            }
        };
        let id = value.get("id").cloned();
        let request = match serde_json::from_value::<Request>(value) {
            Ok(request) if request.jsonrpc == "2.0" => request,
            _ => {
                return Some(error_response(
                    id.unwrap_or(Value::Null),
                    INVALID_REQUEST,
                    "expected a JSON-RPC 2.0 request",
                ));
            }
        };
        // Notifications (initialized, cancelled) need no answer, and this server has no state
        // that they change.
        let id = request.id?;
        Some(match self.call(&request.method, request.params) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error_response(id, code, &message),
        })
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => Ok(initialize_result(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "prompts/list" => Ok(json!({ "prompts": [{
                "name": tools::AGENT_PROMPT_NAME,
                "description": tools::AGENT_PROMPT_DESCRIPTION,
            }] })),
            "prompts/get" => {
                let params: GetPromptParams = serde_json::from_value(params)
                    .map_err(|error| (INVALID_PARAMS, error.to_string()))?;
                if params.name != tools::AGENT_PROMPT_NAME {
                    return Err((INVALID_PARAMS, format!("unknown prompt: {}", params.name)));
                }
                Ok(json!({
                    "description": tools::AGENT_PROMPT_DESCRIPTION,
                    "messages": [{
                        "role": "user",
                        "content": { "type": "text", "text": tools::AGENT_PROMPT },
                    }],
                }))
            }
            "tools/call" => {
                let params: CallParams = serde_json::from_value(params)
                    .map_err(|error| (INVALID_PARAMS, error.to_string()))?;
                self.call_tool(&params.name, params.arguments)
            }
            other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
        }
    }

    fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, (i64, String)> {
        let output = match name {
            tools::EXTRACT_TOOL_NAME => serde_json::from_value::<ExtractArguments>(arguments)
                .map_err(anyhow::Error::from)
                .and_then(|arguments| {
                    self.require_documents()?;
                    // Requests are handled one at a time, so the lock is never contended.
                    let mut models = self
                        .models
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let help = models.help(&self.index, &arguments.question);
                    tools::extract(
                        &self.index,
                        &arguments.question,
                        arguments.vendor,
                        arguments.limit,
                        help,
                    )
                }),
            tools::SEARCH_TOOL_NAME => serde_json::from_value::<SearchArguments>(arguments)
                .map_err(anyhow::Error::from)
                .and_then(|arguments| {
                    self.require_documents()?;
                    tools::search(
                        &self.index,
                        &arguments.query,
                        arguments.vendor,
                        arguments.limit,
                    )
                }),
            tools::READ_PAGE_TOOL_NAME => serde_json::from_value::<ReadPageArguments>(arguments)
                .map_err(anyhow::Error::from)
                .and_then(|arguments| {
                    self.require_documents()?;
                    tools::read_page(&self.index, &arguments.id, arguments.page)
                }),
            other => return Err((INVALID_PARAMS, format!("unknown tool: {other}"))),
        };
        // Tool failures are results the model can read, not protocol errors.
        Ok(match output {
            Ok(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
            Err(error) => json!({
                "content": [{ "type": "text", "text": format!("{error:#}") }],
                "isError": true,
            }),
        })
    }

    fn require_documents(&self) -> anyhow::Result<()> {
        if self.index.status()?.documents == 0 {
            anyhow::bail!(
                "the documentation index is empty: open SpecWeave and choose the library with `docs: set library`"
            );
        }
        Ok(())
    }
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|requested| PROTOCOL_VERSIONS.contains(requested))
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false },
            "prompts": { "listChanged": false },
        },
        "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": tools::EXTRACT_TOOL_NAME,
            "description": tools::EXTRACT_TOOL_DESCRIPTION,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": {
                        "type": "string",
                        "description": "The question, in the words of the manuals, for example `microcode update header fields`."
                    },
                    "vendor": {
                        "type": "string",
                        "description": "Only documents of this vendor, for example `Intel`, `AMD` or `Torven`."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": tools::MAX_EXTRACT_PARAGRAPHS,
                        "description": "How many paragraphs to match (default 12, at most 40); tables and continuations of the matched paragraphs come on top."
                    }
                },
                "required": ["question"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": tools::SEARCH_TOOL_NAME,
            "description": tools::SEARCH_TOOL_DESCRIPTION,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The words to search for, for example `microcode update header` or `\"extended signature table\"`."
                    },
                    "vendor": {
                        "type": "string",
                        "description": "Only documents of this vendor, for example `Intel`, `AMD` or `Torven`."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": tools::MAX_SEARCH_RESULTS,
                        "description": "How many results to return (default 10, at most 30)."
                    }
                },
                "required": ["query"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        },
        {
            "name": tools::READ_PAGE_TOOL_NAME,
            "description": tools::READ_PAGE_TOOL_DESCRIPTION,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The document id from `docs_search`: a catalog id such as `intel-sdm-vol3a`, or a path such as `docs/adr/ADR-9101.md`."
                    },
                    "page": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "The page of a PDF, or the section number of a Markdown document, starting at 1."
                    }
                },
                "required": ["id", "page"]
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }
    ])
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use specweave_docs::Library;

    const NO_MODELS: &str =
        "the local models are not downloaded: run `docs: download models` in SpecWeave";

    /// A library with no PDFs and one mirrored Markdown document, so the tests need no PDFium.
    fn server() -> (tempfile::TempDir, Server) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let root = directory.path();
        std::fs::write(
            root.join("catalog.json"),
            r#"{"schema": 1, "documents": []}"#,
        )
        .expect("catalog");
        std::fs::create_dir_all(root.join("torven/docs/adr")).expect("mirror");
        std::fs::write(
            root.join("torven/SOURCE.json"),
            r#"{"commit": "b751f918c5aa94267231620208e5ab920bd3822c", "date": "2026-12-24"}"#,
        )
        .expect("source");
        std::fs::write(
            root.join("torven/docs/adr/ADR-9101.md"),
            "# ADR-9101 Energia\n\nIntroduzione.\n\n## Decisione\n\nUsare HWP e CPPC.\n",
        )
        .expect("document");
        let index = Index::open_in_memory().expect("index");
        let library = Library::load(root).expect("library");
        index
            .update(&library, None, &|| false, &mut |_| {})
            .expect("update");
        let models = directory.path().join("models");
        (directory, Server::new(index, models))
    }

    fn request(server: &Server, message: Value) -> Value {
        server
            .handle(&message.to_string())
            .expect("a request has a response")
    }

    fn tool_text(response: &Value) -> (&str, bool) {
        let result = &response["result"];
        (
            result["content"][0]["text"].as_str().expect("text content"),
            result["isError"].as_bool().expect("isError"),
        )
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        let (_directory, server) = server();
        let response = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } }),
        );
        assert_eq!(response["id"], 1);
        assert_eq!(response["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(response["result"]["serverInfo"]["name"], "specweave-docs");
        assert!(response["result"]["capabilities"]["tools"].is_object());
        assert!(response["result"]["capabilities"]["prompts"].is_object());

        let newer = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": { "protocolVersion": "2099-01-01" } }),
        );
        assert_eq!(newer["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[test]
    fn notifications_get_no_response() {
        let (_directory, server) = server();
        assert_eq!(
            server.handle(r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#),
            None
        );
    }

    #[test]
    fn lists_the_three_tools() {
        let (_directory, server) = server();
        let response = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list" }),
        );
        let names: Vec<&str> = response["result"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .map(|tool| tool["name"].as_str().expect("name"))
            .collect();
        assert_eq!(names, vec!["docs_extract", "docs_search", "docs_read_page"]);
    }

    #[test]
    fn tools_return_the_shared_text() {
        let (_directory, server) = server();
        let search = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "docs_search", "arguments": { "query": "CPPC" } } }),
        );
        assert_eq!(
            tool_text(&search),
            (
                "1. `docs/adr/ADR-9101.md` §Decisione (torven b751f91)\n   ADR-9101 Energia — id `docs/adr/ADR-9101.md`, section 2\n   Usare HWP e **CPPC**.\n",
                false
            )
        );
        let read = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "docs_read_page", "arguments": { "id": "docs/adr/ADR-9101.md", "page": 2 } } }),
        );
        assert_eq!(
            tool_text(&read),
            (
                "`docs/adr/ADR-9101.md` §Decisione (torven b751f91)\nADR-9101 Energia\n\nUsare HWP e CPPC.",
                false
            )
        );
        let extract = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "docs_extract", "arguments": { "question": "CPPC" } } }),
        );
        assert_eq!(
            tool_text(&extract),
            (
                tools::extract(
                    &server.index,
                    "CPPC",
                    None,
                    None,
                    tools::ExtractHelp {
                        reranker: Err(NO_MODELS.into()),
                        meaning: Err(NO_MODELS.into()),
                    },
                )
                .expect("extract")
                .as_str(),
                false
            )
        );
        assert!(
            tool_text(&extract)
                .0
                .ends_with("section 2\n\nUsare HWP e CPPC.\n")
        );
        assert!(tool_text(&extract).0.contains(&format!(
            "found and ordered by word matches only ({NO_MODELS})"
        )));
    }

    #[test]
    fn offers_the_torven_prompt() {
        let (_directory, server) = server();
        let list = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 20, "method": "prompts/list" }),
        );
        assert_eq!(list["result"]["prompts"][0]["name"], "torven");
        let prompt = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 21, "method": "prompts/get", "params": { "name": "torven" } }),
        );
        let message = &prompt["result"]["messages"][0];
        assert_eq!(message["role"], "user");
        assert_eq!(message["content"]["text"], tools::AGENT_PROMPT);
        let unknown = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 22, "method": "prompts/get", "params": { "name": "other" } }),
        );
        assert_eq!(unknown["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn tool_failures_are_readable_results() {
        let (_directory, server) = server();
        let missing = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "docs_read_page", "arguments": { "id": "unknown", "page": 1 } } }),
        );
        assert_eq!(
            tool_text(&missing),
            ("`unknown` is not in the documentation library", true)
        );
        let bad_arguments = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "docs_search", "arguments": {} } }),
        );
        assert!(
            tool_text(&bad_arguments)
                .0
                .contains("missing field `query`")
        );
        assert!(tool_text(&bad_arguments).1);
    }

    #[test]
    fn an_empty_index_explains_what_to_do() {
        let server = Server::new(
            Index::open_in_memory().expect("index"),
            PathBuf::from("models"),
        );
        let response = request(
            &server,
            json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "docs_search", "arguments": { "query": "x" } } }),
        );
        let (text, is_error) = tool_text(&response);
        assert!(is_error);
        assert!(text.contains("docs: set library"));
    }

    #[test]
    fn protocol_errors_use_json_rpc_codes() {
        let (_directory, server) = server();
        let code = |response: Value| response["error"]["code"].as_i64().expect("error code");
        assert_eq!(
            code(server.handle("{not json").expect("response")),
            PARSE_ERROR
        );
        assert_eq!(
            code(request(
                &server,
                json!({ "jsonrpc": "1.0", "id": 8, "method": "ping" })
            )),
            INVALID_REQUEST
        );
        assert_eq!(
            code(request(
                &server,
                json!({ "jsonrpc": "2.0", "id": 9, "method": "resources/list" })
            )),
            METHOD_NOT_FOUND
        );
        assert_eq!(
            code(request(
                &server,
                json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": { "name": "rm", "arguments": {} } })
            )),
            INVALID_PARAMS
        );
        assert_eq!(
            request(
                &server,
                json!({ "jsonrpc": "2.0", "id": 11, "method": "ping" })
            )["result"],
            json!({})
        );
    }
}
