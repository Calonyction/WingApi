# Install the WingApi Skill

[Install the CLI](cli.md) first. The Skill teaches Codex and Claude Code how to find operations, preview requests and evaluate results.

## Manual installation

Copy the entire `wingapi` directory from the [main branch](https://github.com/Calonyction/WingApi/tree/main/skills/wingapi), including `references/` and `agents/`. Check any existing directory before replacing it.

| Client | Installed file |
| --- | --- |
| Codex | `$HOME/.agents/skills/wingapi/SKILL.md` |
| Claude Code | `$HOME/.claude/skills/wingapi/SKILL.md` |

Development builds with **Settings → AI setup → Official Skill** can install it for the selected client.

## Verify installation

Start a new chat in the repository and try this prompt. Expect the agent to find `case_books`.

```text
Use the WingApi Skill to inspect examples/orbit-books. List Books cases and preview Check books in Development. Do not send requests or edit files.
```
