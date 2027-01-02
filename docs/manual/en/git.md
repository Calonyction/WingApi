# Git collaboration

Install Git and open the folder containing `wingapi.yaml` in your team repository.

## Review an API change

1. Edit a parameter on a branch, save and open **Git changes** in the status bar.
2. Check paths, required fields and types in the field view. Switch to the YAML diff for the source.
3. Run affected cases and check staged changes for secrets and `.wingapi-local/` before committing.

![Field-level API changes](../../assets/git.png)

## Resolve conflicts

Compare the base, current and incoming versions field by field. Preserve operation IDs so linked cases keep working. Run `wingapi check` in the project directory after merging.
