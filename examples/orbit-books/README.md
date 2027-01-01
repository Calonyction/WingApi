# Orbit Books API

A fictional library catalog for exploring WingApi. The project contains 64 requests, eight linked test cases and two documentation sites. It uses no live accounts, credentials or production service.

## Run it locally

Open this directory as a WingApi project. With the WingApi CLI on your PATH, run this command here.

```sh
wingapi mock start --port 8787
```

In a second terminal in this directory, run the following commands.

```sh
wingapi check
wingapi send case_books --env Development
wingapi send case_authors --env Development
wingapi docs validate
wingapi docs build --site catalog --output catalog.html
```

Select **Development** in the desktop app to use the same server. Only Development points to the local mock. Staging and Production use reserved example domains. Stop the mock with **Ctrl+C**.

## What to explore

| Collection | Linked case | Try this |
| --- | --- | --- |
| Books | `case_books` | Inspect the query parameters on [List books](services/books/list_books.yaml). |
| Authors | `case_authors` | Follow an author’s books or interviews. |
| Libraries | `case_libraries` | Browse events and shelves. |
| Members | `case_members` | Inspect the member profile and reading history. |
| Reading lists | `case_lists` | Add a list using a JSON request body. |
| Reviews | `case_reviews` | Compare the response shapes for comments and votes. |
| Categories | `case_categories` | Explore related authors and topics. |
| Webhooks | `case_webhooks` | Inspect sample deliveries without contacting a webhook destination. |

Mock responses are static. Writes do not persist and filters do not change the results. The sample pre-request script is disabled. The main documentation site covers all eight collections. The catalog site includes Books, Authors and Libraries.

This example is part of WingApi and uses GPL-3.0-only.
