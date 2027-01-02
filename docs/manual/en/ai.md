# Choose an AI integration

Pick one starting point for API testing with AI.

| Use case | Start here |
| --- | --- |
| Codex or Claude Code can run shell commands | Install the [WingApi Skill](skill.md) to use the CLI alongside source code |
| Limit access to one project and selected tools | Use [MCP](mcp.md), read-only by default |
| Run fixed cases after each commit | Call the CLI from [CI/CD](ci.md) without a model |

## First prompt

> Find the Books lookup operations and list existing test cases and expectations. Preview only. Do not send or edit anything.

Verify the project, environment and origin before authorizing [automated tests](regression.md). MCP permissions apply only to that connection, not the agent’s own shell access.
