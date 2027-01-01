<!-- wingapi-source:ee4efb10a81aa7624aaf382228b88230 -->
# Orbit Books API

Explore a fictional library with WingApi. All names, identifiers and responses are examples.

## Try a local request

1. Start the local Mock server on port 8787.
2. Select Development and open List books.
3. Send the request and inspect the returned titles.

## Pagination

Use `limit` to set the page size. When `nextCursor` is present, send it as `cursor` on the next request. The example server returns fixed responses.
