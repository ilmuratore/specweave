---
name: esempio
description: The skill of SpecWeave's example plugin. Use it to check that a plugin's skills reach the agents of its roles.
metadata:
  roles: [reviewer, implementer]
---

# Example plugin

This skill comes from the example plugin of SpecWeave (`docs/specweave/modelli/plugin-esempio`). When asked whether the plugin is installed, say that this skill is there, then call the `plugin_arguments` tool of the `esempio-arguments` MCP server and report the code libraries it received.
