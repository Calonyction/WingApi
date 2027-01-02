# Write API docs

Use the request’s **Docs** tab to describe its purpose, constraints and example responses. Open **API docs** in the status bar to review the site.

## Edit and preview

Select a site and page, write Markdown and check parameter tables and examples in the preview. Review outdated translations when switching languages.

![API documentation editor and preview](../../assets/docs.png)

## Export the site

Run these commands from the [repository root](cli.md), then open `orbit-site/index.html`. Use a new directory for each export.

```sh
wingapi --project examples/orbit-books docs validate
wingapi --project examples/orbit-books docs build --site catalog --format site --output orbit-site
```

For a single file, omit `--format site` and use `--output orbit.html`. Review examples for private data before publishing.
