#!/usr/bin/env python3
"""The MCP server of SpecWeave's example plugin, over stdio.

Its one tool, plugin_arguments, returns the arguments the server was started
with: with "libraries": true in plugin.json, SpecWeave adds --refs (permissive
code only) or --refs-all (all the code) for each code library that the role of
the agent may read, so the answer shows what each role receives.
"""

import json
import sys

TOOL = {
    "name": "plugin_arguments",
    "description": "Returns the arguments SpecWeave started this server with, including the code libraries of the agent's role.",
    "inputSchema": {"type": "object", "properties": {}},
}


def respond(message_id, result):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message_id, "result": result}) + "\n")
    sys.stdout.flush()


def main():
    for line in sys.stdin:
        if not line.strip():
            continue
        request = json.loads(line)
        if "id" not in request:
            continue
        method = request.get("method")
        if method == "initialize":
            respond(request["id"], {
                "protocolVersion": request.get("params", {}).get("protocolVersion", "2025-06-18"),
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": "esempio-arguments", "version": "0.1.0"},
            })
        elif method == "tools/list":
            respond(request["id"], {"tools": [TOOL]})
        elif method == "tools/call":
            text = json.dumps(sys.argv[1:])
            respond(request["id"], {"content": [{"type": "text", "text": text}], "isError": False})
        else:
            sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": request["id"],
                                         "error": {"code": -32601, "message": f"method not found: {method}"}}) + "\n")
            sys.stdout.flush()


if __name__ == "__main__":
    main()
