# Bug: plugin detail page shows the OLDEST version in the "latest version" card

## Summary

On the DBX Marketplace plugin detail page, the "最新版本 / Latest version" card
shows the **oldest** version while the title badge (from `latestVersion`) shows
the correct latest one. Reproduced on `com.zsky1.apifox` (versions 1.1.0 and 1.1.3):

- Title badge: `v1.1.3` (correct, from `latestVersion`)
- "最新版本" card: `v1.1.0`, released `2026-11-30` (wrong — that is 1.1.0's `releasedAt`)

## Root cause

The two metadata files produced by this repository order `versions` differently:

| File | `versions` order | Producer |
|---|---|---|
| `catalog/index.json` | `[1.1.3, 1.1.0]` — **newest first** | `scripts/validate.mjs`: `normalized.versions.sort((a, b) => b.version.localeCompare(a.version, undefined, { numeric: true }))` |
| `plugins/<id>.json` | `[1.1.0, 1.1.3]` — oldest first | `scripts/finalize-candidates.mjs`: `plugin.versions.push(version)` |

The client reads `catalog/index.json` (confirmed from the binary: built-in catalog
URL `https://dl.dbxio.com/catalog/index.json`, fallback
`https://raw.githubusercontent.com/t8y2/dbx-store/main/catalog/index.json`) and
the detail card appears to read the **last element** of `versions` — which is only
the latest version if the array is oldest-first, as in `plugins/<id>.json`.
Because the catalog sorts newest-first, the last element is the oldest version.

This affects every plugin with more than one published version; I checked 11
other multi-version plugins in the catalog and all of them are newest-first too.

## Expected behavior

The "latest version" card should use the `latestVersion` field (or `versions[0]`
given the catalog's newest-first order), not `versions[versions.length - 1]`.

## Suggested fixes

Pick one:

1. **Client side (recommended):** read `latestVersion` for the "latest version"
   card, as the title badge already does.
2. **Catalog side:** keep `versions` oldest-first in `catalog/index.json` too,
   matching `plugins/<id>.json` and the client's apparent assumption.

Option 1 is safer because the catalog's newest-first order is useful for the
"update history" view.

## Data verification

- `https://dl.dbxio.com/catalog/index.json` → `com.zsky1.apifox.latestVersion = 1.1.3`,
  `versions = ["1.1.3", "1.1.0"]`
- `https://raw.githubusercontent.com/t8y2/dbx-store/main/catalog/index.json` → same
- `plugins/com.zsky1.apifox.json` → `latestVersion = 1.1.3`,
  `versions = ["1.1.0", "1.1.3"]`
- `1.1.0.releasedAt = 2026-11-29T17:43:40.947Z` (= 2026-11-30 01:43 UTC+8),
  which is exactly the date shown in the wrong card.
