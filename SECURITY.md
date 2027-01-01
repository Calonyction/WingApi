# Security and privacy

## Report a concern

Do not post credentials, traffic captures, private project files or sensitive reproduction details in public issues. Use the repository’s private vulnerability reporting option if available. If there is no private channel, request one without disclosing the details. Include the affected WingApi version, operating system and impact in your private report.

## What stays on disk

- WingApi stores project files locally. Shared variables and saved request examples may be committed to Git.
- Ordinary local variables default to plain text in `.wingapi-local/<project ID>.json`. Exclude this directory when sharing an archive.
- Use **Private variables** to store a secret in the operating system’s credential store. Reference it with `{{vault:token}}`. The supported backends are macOS Keychain, Windows Credential Manager and Linux Secret Service.
- Desktop HTTP and GraphQL requests reuse matching same-origin cookies by default. WingApi keeps these cookies in memory and saves the setting locally for each project and environment. Clear them or disable reuse in **Settings → Cookies**.
- A full cURL copy can contain credentials. Use the redacted copy and inspect custom fields, paths, bodies and attachments before sharing.
- Documentation exports can include Markdown in both languages. Check hand-written examples and the site outline.

## Before running a shared project

Review environment URLs, attached files, inherited authentication and scripts. Sending from the desktop app runs enabled actions. A script with access to an authorized key can use that key. Grant only the permissions needed for the current task.

The desktop MCP preset starts read-only. A separately launched CLI uses the operating system permissions of its user. Local MCP transport does not determine what a connected AI client shares with its provider.

Mock, capture and load testing are optional. Only capture traffic or run tests you are authorized to perform. Enable mobile proxy access only on a trusted network. Stop local services after use.

## Builds

The macOS build script uses an ad hoc signature without notarization. The Windows and Linux packaging scripts produce unsigned artifacts. Build from source you trust and verify the origin of any binary you install.
