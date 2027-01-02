# Requests and responses

Use `⌘ N` or `Ctrl N` to start a request. For the [sample project](first.md), start Local Mock first.

## Send an HTTP request
1. Select `GET`, enter `{{baseUrl}}/v1/books` and select **Development**.
2. Add `limit=3` under **Params**. For a POST request, select JSON under **Body**.
3. Preview the resolved URL and headers, then select **Send**. Save with `⌘ S` or `Ctrl S`.

## Read the response

Check status, time and size. Search for `title` in the body and check `Content-Type` under Headers. Add [assertions](tests.md) to verify the result.

## GraphQL

Select GraphQL under **New or import**. Enter the endpoint, query and variables. Load a local schema if introspection is disabled. Check the response’s `errors` even on HTTP 200.
