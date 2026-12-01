## Plugin submission
- Plugin ID: `com.zsky1.apifox`
- Version: `1.1.3`
- Publisher ID: `zsky1`
- Previous listing: `1.1.0` (PR #602, signed and merged). This submission only adds a version.

## Source repository and tag
https://github.com/zsky1/apifox-polaris-api — tag `v1.1.3`, release `v1.1.3`.
All unsigned target packages are built by the repository's `plugin-release.yml`
via `t8y2/dbx/.github/workflows/plugin-release-reusable.yml@main` from that tag.
The `sha256` / `size` in `candidates/com.zsky1.apifox.json` pin those exact unsigned bytes.

`1.1.1` and `1.1.2` were local self-test builds and were never tagged, released or
listed; the listing therefore moves `1.1.0` → `1.1.3` in one step.

This is a community fork of an upstream `polaris-api` derivative. The original
authors and license are attributed in the packaged `NOTICE` (Apache-2.0 §4);
the fork relationship is stated in the listing description.

## What changed in 1.1.3
1. **Pre-request / post-response scripts.** The request editor gains two tabs whose
   bodies are stored in the `.http` file itself (pre: `{% ... %}` before the request
   line, post: `> {% ... %}` after the body). Scripts use the Apifox / Postman
   vocabulary: `pm.request.url/.method/.body/.body.raw`, `pm.request.headers.get/
   upsert/set/add/remove`, `pm.response.code/.status/.text/.json()`,
   `pm.globals` / `pm.environment` / `pm.variables`, `CryptoJS.MD5/SHA1/SHA256/
   HmacMD5/HmacSHA256` (plus `enc.Hex` / `enc.Base64`), `require('crypto-js')`,
   `client.test` / `pm.test` / `pm.expect`, `console.log`. A pre-script can rewrite
   URL / headers / body and write variables back; a post-script can assert on the
   response. Logs, assertions and errors are shown in the response script tab, with
   line numbers pointing at the offending line of the user's own script.
2. **Fixed a UI scoping bug** introduced in 1.1.1: after a request succeeded the
   interface threw `ReferenceError: r is not defined`, discarded the response and
   displayed a request failure. From a user's point of view every request failed
   although it had already been sent. Covered by a new regression test
   (`tools/send-path.test.mjs`, runs `send()` under `node:vm`).
3. Script compatibility fixes: `pm.request.body.raw` returns the request body,
   `headers.upsert({key, value})` accepts the object form, `pm.test` / `pm.expect`
   and `require('crypto-js')` are supported, and script errors carry line numbers.

## Script execution model (new surface, disclosed in full)
- Script text is **written by the user** in their own `.http` file, exactly like the
  request URL or a cURL snippet; the plugin does not fetch or generate scripts.
- It is executed by the **Rust sidecar's embedded QuickJS** (`rquickjs`), not by the
  UI. The sandboxed iframe still forbids `eval`, and no user code ever runs there.
- The embedded runtime exposes only the API listed above plus `JSON`, `Math`, `Date`,
  `console`. There is **no** network access, **no** filesystem access, **no** process
  or shell access, **no** timers / `Promise` / `fetch` / arbitrary `require`, and no
  host API surface (`dbxPlugin` is not reachable from scripts).
- Scripts run synchronously with the request, one runtime per request, and are
  discarded afterwards; a script error is reported in the UI and never blocks the
  request (the request is then sent with its original content).
- SSE streamed responses skip the post-script because there is no complete body to
  hand over until the stream ends.

## Capabilities and user workflow
- Workbench contribution `com.zsky1.apifox.workbench` (label: apifox-polaris-api).
- The plugin keeps the upstream `.http` file-first API client intact: local
  `.http` / `.rest` source editing, syntax highlighting, multi-tab, environment
  variables, cURL import/export, multipart/form-data, streaming SSE and
  WebSocket sessions. Requests are sent by the native sidecar (reqwest).
- Apifox integration is **read-only**: from the toolbar button "⇅ Apifox" the
  user configures Project ID / Access Token, tests the connection, and pulls
  the project's API tree and environments into local files. No local change is
  ever written back to Apifox; all write RPCs were removed from the sidecar.
- Source of truth remains the local workspace (`wpa-workspace.json` +
  `.http` files); the workbench contains no separate data store.

## Permissions, data access, and network access
Manifest permissions (unchanged from 1.1.0 — no new permission was added for scripts):
- `host.storage` — persist plugin settings (Apifox base URL, Project ID,
  Access Token, API/Client version headers) in plugin-local storage; read/write
  the user-selected workspace files via host file APIs.
- `host.events` — receive host lifecycle events (used for tab/workbench
  integration); no plugin-generated events are emitted.

File access: only the workspace directory the user selects (the `.http` /
`.rest` files, `http-client.env.json`, `wpa-workspace.json`, and `_history/` /
`_results/` subdirectories under it). No other filesystem locations are read
or written by the plugin logic.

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
JSON-RPC sidecar over stdio.
- No listening ports; no child processes spawned by the sidecar.
- Filesystem writes are limited to the selected workspace (API history,
  request/response snapshots, pulled `Apifox-*.http` and `http-client.env.json`)
  and to plugin-local settings storage.
- Uses reqwest (rustls + native roots) for outgoing HTTP and tungstenite for
  WebSocket. No shell execution, no dynamic native code loading, no `dlopen`.
- The only interpreter in the process is the embedded QuickJS used for the
  optional pre/post scripts described above; it cannot reach the network, the
  filesystem or host APIs.

## License
Apache-2.0 (LICENSE and NOTICE are shipped in the package root).

## Homepage or support URL
https://github.com/zsky1/apifox-polaris-api

## Confirmation
- [x] The candidate packages are unsigned and match the disclosed source tag.
- [x] I have not included private keys, tokens, credentials, or proprietary data.
- [x] The candidates are listed in `candidates/com.zsky1.apifox.json`; `plugins/` and `catalog/` were not edited manually.
