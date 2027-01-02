# Environments and variables

Switch environments to reuse a request across services. Write each changing value as `{{name}}`.

## Set the base URL
1. Open **Manage environments and variables**. Select or create `Development`.
2. Add `baseUrl` with value `http://127.0.0.1:8787` and save.
3. Set the URL to `{{baseUrl}}/v1/books`. The preview should show `http://127.0.0.1:8787/v1/books`.

![Environment variables and local values](../../assets/environments.png)

## Switch environments

Choose the environment in the top menu and preview again. If the URL looks wrong, inspect variable sources and overrides. Local values are plain text, so use the [system credential store](auth.md) for tokens.
