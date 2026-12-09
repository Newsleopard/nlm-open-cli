---
name: nlm-edm-automation
version: 0.1.2
description: "EDM Automation: Trigger automation workflows with recipient targeting."
metadata:
  openclaw:
    category: "group"
    domain: "automation"
    requires:
      bins: ["nlm"]
      skills: ["nlm-shared", "nlm-edm"]
---

# EDM Automation

> **Prerequisites:** `nlm-shared` (global flags, output formats), `nlm-edm` (auth, rate limits)

Trigger or stop automation workflows in the Newsleopard EDM system.

## Commands

| Command | Description |
|---------|-------------|
| `nlm edm automation trigger` | Trigger or terminate an automation workflow |

## Parameter Reference

### trigger

| Parameter | Required | Description |
|-----------|----------|-------------|
| `--workflow` | Yes | Workflow identifier |
| `--event` | Yes | Automation action: `TRIGGER` (start) or `TERMINATE` (stop) |
| `--recipients` | No* | Comma-separated recipient emails or JSON recipient array |
| `--recipients-file` | No* | File with recipient emails (one per line) or JSON recipient array |

*One of `--recipients` or `--recipients-file` is required (mutually exclusive).

## Examples

```bash
# Start an automation workflow for specific recipients
nlm edm automation trigger --workflow AUTO001 --event TRIGGER \
  --recipients user@example.com,new@example.com

# Trigger from a recipients file
nlm edm automation trigger --workflow AUTO001 --event TRIGGER \
  --recipients-file new_signups.txt

# Stop an active automation workflow for a recipient
nlm edm automation trigger --workflow AUTO001 --event TERMINATE \
  --recipients user@example.com

# Dry-run to preview
nlm edm automation trigger --workflow AUTO001 --event TRIGGER \
  --recipients user@example.com --dry-run
```

## Notes

- Automation workflows must be pre-configured in the Newsleopard dashboard
  before they can be triggered via the CLI.
- `--event` accepts `TRIGGER` or `TERMINATE` (case-insensitive, normalized to uppercase); other values fail client-side validation with exit code 2.
- The `--recipients` and `--recipients-file` flags are mutually exclusive.

