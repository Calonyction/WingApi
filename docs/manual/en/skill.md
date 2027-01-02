# Install the WingApi Skill

[Install the CLI](cli.md) first. The Skill teaches Codex and Claude Code how to find operations, preview requests and evaluate results.

## Manual installation

Copy the entire `wingapi` directory from the [main branch](https://github.com/Calonyction/WingApi/tree/main/skills/wingapi), including `references/` and `agents/`. Check any existing directory before replacing it.

| Client | Installed file |
| --- | --- |
| Codex | `$HOME/.agents/skills/wingapi/SKILL.md` |
| Claude Code | `$HOME/.claude/skills/wingapi/SKILL.md` |

Development builds with **Settings → AI setup → Official Skill** can install it for the selected client.

## Update an existing installation

The desktop installer preserves existing directories. Back up custom edits and sync `SKILL.md`, `references/workflows.md` and `agents/openai.yaml` from the same revision as the CLI. Each client reads its own directory. Open a new chat and ask the assistant to identify its CLI path and available commands.

The Skill can use the CLI directly. If you also use [MCP](mcp.md), check its server command and permissions separately. Installing the Skill leaves existing connections unchanged.

## Verify installation

Start a new chat in the repository and try this prompt. Expect the agent to find `case_books`.

```text
Use the WingApi Skill to inspect examples/orbit-books. List Books cases and preview Check books in Development. Do not send requests or edit files.
```

## Reuse the same cases with AI

> Use the WingApi Skill to preview case_books followed by case_authors in the Development environment of examples/orbit-books. Reuse these steps to preview 2 RPS for 5 seconds and 4 RPS for 5 seconds. Allow only http://127.0.0.1:8787. Report methods, assertion counts and request budgets. Do not send requests or edit files.

Expect two functional requests planned, at most 30 load requests planned and zero sent. Compare the [runnable examples](load.md). Confirm the load scope separately from functional testing.
