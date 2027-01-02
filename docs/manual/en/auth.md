# Authentication

Open **Auth** on a request and choose the scheme required by the service.

## Bearer Token

Save the token as `token` in the system credential store. Enter `{{vault:token}}` in the Bearer token field. Avoid adding a second Authorization header manually.

## Diagnose a 401

Check the environment, expiry and inherited auth. For session logins check [same-origin cookies](settings.md). Do not assume a CLI or AI run inherits a desktop login.
