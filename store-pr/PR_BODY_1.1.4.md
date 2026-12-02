## Plugin submission
- Plugin ID: `com.zsky1.apifox`
- Version: `1.1.4`
- Publisher ID: `zsky1`
- Previous listing: `1.1.3` (signed and merged). This submission only adds a version — permissions, capabilities and sidecar behavior are unchanged.

## Source repository and tag
https://github.com/zsky1/apifox-polaris-api — tag `v1.1.4`, release `v1.1.4`.
All unsigned target packages are built by the repository's `plugin-release.yml`
via `t8y2/dbx/.github/workflows/plugin-release-reusable.yml@main` from that tag.
The `sha256` / `size` in `candidates/com.zsky1.apifox.json` pin those exact unsigned bytes.

## What changed in 1.1.4
1. **Requests can be moved.** A request segment can now be dragged onto another
   folder header, another `.http` file header, or the body area of either, and it
   lands there. The ✎ dialog on a request row additionally offers a "target
   folder / file" selector, so the same move can be done without dragging
   (rename + move in one step). Empty folders are offered too; the first request
   moved into one materialises a `<folder>.http` inside it.
2. **Reordering inside a file.** Dragging up/down inserts at the indicated
   position (a 2px insertion line) instead of always appending to the end;
   the sidebar auto-scrolls when the pointer rests near its top/bottom edge, so
   long request lists are reachable.
3. **The move is a byte-preserving relocation, not a re-serialisation.** The
   segment is cut from the source by byte offsets and appended verbatim: comments,
   blank lines, the `@interface_id` marker and pre/post scripts travel with it, and
   the rest of both files is left untouched. A move touches two files, so both
   modification times are checked first; if either file was changed externally in
   the meantime the move is abandoned with a message instead of overwriting.
4. **Pulled requests keep their identity.** Requests moved out of a
   `Apifox-*.http` file are tombstoned locally so that a later Apifox pull skips
   them instead of recreating duplicates; moving one back clears the tombstone.
5. **Fixes.** A `Cannot read properties of undefined` crash during Apifox pull
   (introduced in 1.1.3) that aborted the whole sync; and drop targets now cover a
   folder's body, so dropping on the empty area below a folder's files no longer
   falls through to the workspace root.

## Capabilities and user workflow
- Workbench contribution `com.zsky1.apifox.workbench` (label: apifox-polaris-api).
- The plugin keeps the upstream `.http` file-first API client intact: local
  `.http` / `.rest` source editing, syntax highlighting, multi-tab, environment
  variables, cURL import/export, multipart/form-data, streaming SSE and
  WebSocket sessions. Requests are sent by the native sidecar (reqwest).
- Requests can be moved between folders / `.http` files and reordered inside a
  file, by drag or from the edit dialog.
- Apifox integration is **read-only**: from the toolbar button "⇅ Apifox" the
  user configures Project ID / Access Token, tests the connection, and pulls
  the project's API tree and environments into local files. No local change is
  ever written back to Apifox; all write RPCs were removed from the sidecar.
- Source of truth remains the local workspace (`wpa-workspace.json` +
  `.http` files); the workbench contains no separate data store.

## Permissions, data access, and network access
Manifest permissions (unchanged since 1.1.0 — no new permission was added):
- `host.storage` — persist plugin settings (Apifox base URL, Project ID,
  Access Token, API/Client version headers) in plugin-local storage; read/write
  the user-selected workspace files via host file APIs.
- `host.events` — receive host lifecycle events (used for tab/workbench
  integration); no plugin-generated events are emitted.

File access: only the workspace directory the user selects (the `.http` /
`.rest` files, `http-client.env.json`, `wpa-workspace.json`, and `_history/` /
`_results/` subdirectories under it). The move feature reads and writes only the
two `.http` files involved, both inside that same workspace; it never touches
paths outside it and never creates files outside the workspace.

Network access:
- The Rust sidecar sends the user's own HTTP requests to whatever host the user
  puts in the request URL (that is the core function of an API client).
- For Apifox pull only, it calls `https://api.apifox.com/v1/...` with the
  user-supplied Bearer token, using `X-Apifox-Api-Version` and
  `X-Client-Version` headers. It falls back to the official `export-openapi`
  endpoint when the private endpoints are unavailable.
- Scripts themselves cannot open connections: the embedded runtime has no network API.
- No telemetry, analytics, or third-party network calls.

Credentials: the Apifox Access Token is stored only in plugin-local storage;
it is never written into `.http` files, logs, or event payloads.

## Native sidecar behavior
The plugin ships one native Rust executable per platform
(`bin/windows-x64/dbx-plugin-apifox.exe`, etc.), launched by the host as a
JSON-RPC sidecar over stdio. **No sidecar change in this version** — the move
feature is implemented entirely in the plugin's UI layer against the host file
APIs.
- No listening ports; no child processes spawned by the sidecar.
- Filesystem writes are limited to the selected workspace (API history,
  request/response snapshots, pulled `Apifox-*.http`, `http-client.env.json`, and
  request segments moved between the workspace's own `.http` files) and to
  plugin-local settings storage.
- Uses reqwest (rustls + native roots) for outgoing HTTP and tungstenite for
  WebSocket. No shell execution, no dynamic native code loading, no `dlopen`.
- The only interpreter in the process is the embedded QuickJS used for the
  optional pre/post scripts; it cannot reach the network, the filesystem or
  host APIs.

## License
Apache-2.0 (LICENSE and NOTICE are shipped in the package root).

## Homepage or support URL
https://github.com/zsky1/apifox-polaris-api

## Confirmation
- [x] The candidate packages are unsigned and match the disclosed source tag.
- [x] I have not included private keys, tokens, credentials, or proprietary data.
- [x] The candidates are listed in `candidates/com.zsky1.apifox.json`; `plugins/` and `catalog/` were not edited manually.
