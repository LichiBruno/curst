# Roadmap

Posting (posting.sh, v3) is the closest terminal API client to curst. This is every feature Posting has that curst doesn't, each designed the way it would work in curst: what it looks like, what it adds to the files on disk, where it goes in the code, and a rough size (S, M or L). The order to build in comes at the end; each item is planned in detail when its step starts.

What curst already has that Posting doesn't: secrets in the OS keychain or an encrypted file with per-origin approval; OpenAPI 2.0, discovery from a docs URL and refresh with a diff; auth inheritance; workflows; bundles and trusted `.curst/` folders; modal vim keys with a `:` command line; auto-save; an opt-in update check.

House rules apply to every item:
- every key works in both presets and can be rebound in `config.toml`;
- the footer shows a feature's keys where it applies, with no explanatory text in pop-ups;
- secrets stay out of files and only go to approved origins;
- each item comes with tests and snapshots, and clippy `-D warnings` stays clean.

---

## 1. Request editing

### 1.1 Duplicate requests and select several (S)
- **Sidebar:** `D` duplicates the request or folder under the cursor as "<name> copy" next to it. Shift+↑/↓ (or `V` then `j`/`k` in vim) selects several rows; then `D` duplicates, `d` deletes after one confirmation, and Enter opens each in its own tab.
- **Code:**
  - a `CollectionStore::duplicate(path)` that copies the file or folder and gets a free slug through `free_slug`, in `curst-core/src/store/collection.rs`;
  - `sidebar.selected` grows into a set in `app/sidebar.rs`;
  - workflows that point at a duplicated item are left alone.

### 1.2 Dynamic variables (S)
- **Syntax:** `{{$uuid}}`, `{{$timestamp}}`, `{{$timestamp_ms}}`, `{{$iso_timestamp}}` and `{{$random_int}}`. Each gets one value per send, the same wherever it appears in that request.
- **Where they work:** the URL, headers, body and auth, as any variable does. The variable editor lists them, read-only, under "built in".
- **Code:** a generated scope consulted first in `curst-core/src/vars.rs` (`resolve_request`), filled once per send in `app/send.rs`. `VarName` accepts the `$` prefix only for these names.

### 1.3 Multipart and file bodies (M)
- **Body types:** `t` on the Body tab cycles through two more:
  - **multipart:** a table of name, value and kind (text or file). A file row's value is a path, with `~` expanded. Each row can have its own content type.
  - **file:** a single path, sent as the whole body, with its content type guessed from the extension.
- **On disk:** `BodyFile::Multipart { parts }` and `BodyFile::File { path }`. Paths are stored as typed and never resolved into the file.
- **Code:**
  - the model's `Body`;
  - `BodyEditor` and `BodyKind` in `app/editor.rs`;
  - `curl_executor.rs`, using libcurl's mime API for multipart and streaming the file for `file`;
  - curl import of `-F` and `--data-binary @path`, and curl export.

### 1.4 Per-request Options tab (M)
- **The tab:** a 5th request tab, **Options**, with rows toggled by Space:
  - follow redirects (on), with a maximum number of hops;
  - verify TLS (on);
  - timeout (blank uses the global one);
  - proxy URL (blank uses `HTTPS_PROXY` and friends);
  - send cookies (on, see 1.6).
- **Defaults:** a collection or folder can set defaults for these and its requests inherit them, as auth does.
- **On disk:** an `[options]` table, written only when something differs from the default.
- **Code:** `Request.options`, read in `curl_executor::perform`. The global `Config` becomes the fallback.

### 1.5 Client certificates (S)
- **Settings:** `[tls] client_cert`, `client_key` and `ca_file` in `config.toml`, plus per-collection overrides in the collection's settings popup.
- **Key passwords:** a password-protected key asks once per session, and its password can be kept as a secret.
- **Code:** in `curl_executor.rs`, libcurl's `ssl_cert`, `ssl_key` and `key_password`.

### 1.6 Cookie jar and a Cookies tab (M)
- **The jar:** an in-memory jar shared by every tab for the session, as Posting does. "Send cookies" in Options turns it off for a request.
- **The tab:** a **Cookies** response tab lists name, value, domain, path and flags, and `y` copies a value.
- **Command:** "clear cookies" in the palette.
- **Secrets:** cookies never go to disk. Cookies the jar holds count as secrets for redirects, so they follow the same origin rule.
- **Code:** a shared jar in `curst-core/src/http`, applied in `perform`, with `Set-Cookie` parsed from responses.

### 1.7 Path parameters `:name` (S)
- **The URL:** `/users/:id` shows a **Path** table (name, value). The value can hold `{{vars}}`.
- **On disk:** an OpenAPI import keeps writing `{{id}}`; the user can choose either form.
- **Code:** path params in the model, filled in before `full_url()`. `::` escapes a literal colon.

### 1.8 Request description (S)
- **The Info tab:** a 6th tab, **Info**, holds a multi-line description, and `E` edits it in `$EDITOR`.
- **Where it shows:** the sidebar shows it in the footer on hover or selection. OpenAPI import fills it from the operation's description.
- **On disk:** a `description` field in the request file.

### 1.9 Variable autocompletion (S)
- **When:** typing `{{` in any field opens a small list under the cursor with every variable in scope, plus the dynamic ones. Secrets are shown masked.
- **Keys:** ↑/↓ choose, Tab or Enter inserts, Esc closes. In vim, this works in insert mode.
- **Code:** a completion pop-up anchored to the field's screen cursor, with a list built from `Scopes`.

---

## 2. Responses

### 2.1 Syntax highlighting (M)
- **What:** JSON, XML, HTML and YAML colored by Content-Type. The theme gets roles `json.key`, `json.string`, `json.number` and `json.literal`, which user themes can set too.
- **Code:** a small hand-written JSON tokenizer in `ui/response.rs`, which keeps the binary small; a basic tag coloring for XML and HTML.

### 2.2 Find in the body (S)
- **Keys:** `/` (or Ctrl+F) opens a find line in the footer, like the vim command line. Enter searches, case-insensitive; `n`/`N` go to the next and previous match, and the matches are highlighted. Esc closes it.
- **Code:** the `CommandLine` pop-up pattern from `app/command.rs`, reused as a find line.

### 2.3 Selecting and copying parts (M)
- **Selecting:** in the response body, `v` starts a selection (`V` selects lines), `y` copies it, and with nothing selected `y` copies the whole body.
- **Headers tab:** `y` copies a value, `Y` copies `Name: value`.

### 2.4 Open in a pager or editor (S)
- **Keys:** `P` opens the body in `$PAGER`, or in `pager_json` (fx, jless) for JSON; `E` opens it in `$EDITOR` read-only.
- **Settings:** `[external] pager`, `pager_json` and `editor`.
- **Code:** the `$EDITOR` handoff already used for request bodies (`edit_in_terminal` in `main.rs`).

### 2.5 JSON tree with a JSONPath filter (L)
- **The view:** `t` on the Body tab switches between text and a tree. In the tree:
  - `h`/`l` (←/→) collapse and expand a node, `E`/`C` expand or collapse everything;
  - `y` copies a node's value, `Y` its path (`$.users[0].name`).
- **The filter:** `/` filters with JSONPath (`$.users[*].name`) and shows the match count.
- **Code:** the tree comes from `serde_json`. JSONPath grows out of the path reader in `curst-core/src/workflow.rs` (`json_value`), extended with `[*]` and `..`.

### 2.6 Image preview (M)
- **What:** PNG, JPEG, GIF and WebP drawn in the body tab with half-block characters, and through the kitty or iTerm image protocols where the terminal has them. Warp may not, so it falls back to blocks.
- **Saving:** `s` saves the original bytes, as it does today.
- **Code:** decoding needs the `image` crate, the one dependency this adds.

### 2.7 Request history (M)
- **Where it shows:** the sidebar gets two tabs, **Collections** and **History**, switched with `[`/`]`. History lists the newest first, with method, status, time and URL.
- **Reopening:** Enter opens an entry in a tab, showing the request as written (templates, never resolved values) and its response, so it can be resent or saved.
- **Storage:** `<data dir>/history/<collection id>.jsonl`. It keeps the last 100 entries and 50 MB of bodies, oldest dropped first, with owner-only permissions.
- **Secrets:** resolved secret values never go in. Request headers are stored as templates, and response bodies are kept unless `history.bodies = false`.
- **Settings:** `history = false` turns it off, and "clear history" is in the palette.

### 2.8 Server-sent events (M)
- **When:** a `text/event-stream` response shows a live event log (time, event name, data). `f` follows new events, Esc stops the stream.
- **Limits:** caps as in Posting, and events are kept in history.
- **Code:** a streaming mode in the executor that sends events to the app as they arrive.

---

## 3. Navigation and layout

### 3.1 Jump mode (M)
- **Keys:** Ctrl+O (`;` in vim) shows a label on every pane, tab, sidebar row and field. Typing the label jumps there.
- **Labels:**
  - fixed: `1` method, `2` URL, `3` sidebar, `4` history, `q` to `y` the request tabs, `a` to `f` the response tabs;
  - other places get letters from what's left, two letters when needed.
- **Code:** labels drawn over regions already recorded for the mouse (`state.region`, `Target`) in `ui/` and `app/mouse.rs`. A label resolves to the same action a click would.

### 3.2 Search requests from anywhere (S)
- **Keys:** Ctrl+G, or `/` in the sidebar, opens a filter line over the sidebar.
- **Matching:** words match name, folder or method (`post users`). The tree narrows as you type, Enter opens the request, Esc clears.
- **Code:** the palette's scorer (`app/palette.rs::score`) applied to the sidebar rows.

### 3.3 Preview tabs (S)
- **Behavior:** opening a request shows it in a preview tab, in italics, which the next request opened replaces. Editing, sending or saving keeps it.
- **Settings:** `preview_tabs = false` turns this off.
- **Code:** a `preview` flag on `Parked` and on the active tab, in `app/tabs.rs`.

### 3.4 Layouts (S)
- **Layouts:** Settings and the palette switch between **stacked** (today's) and **side by side** (request left, response right).
- **Keys:** Alt+Z makes the focused panel full screen; Ctrl+B hides or shows the sidebar.
- **Settings:** `layout = "stacked" | "side-by-side"`.

### 3.5 Reload files changed on disk (M)
- **What:** collections, environments and `config.toml` are rechecked about every second. A tab reloads only if it has no edits; one with edits keeps them, with a notice. This matters for `.curst/` folders edited in git.
- **Code:** a modification-time poll on the existing idle tick (`IDLE_PAUSE` in `main.rs`), reusing `load_all` and `reload_if_unchanged` in `app/tabs.rs`.

### 3.6 More themes (S)
- **What:** 4 to 6 more built-in themes, such as catppuccin, gruvbox, nord and solarized dark and light.
- **Code:** `curst/src/theme.rs` built-ins, picked from Settings as today.

---

## 4. Environments

### 4.1 `.env` files (M)
- **What:** a collection can read `.env` files next to it, layered as `curst.env` → `<env>.env` → `<env>.local.env`. They're read-only in curst, merged under the environment's own variables, and marked "from .env" in the variable editor.
- **Secrets:** a `.local.env` value stays plain text; the docs say to keep it out of git. Keychain secrets remain the safe path.

### 4.2 Shell environment (S)
- **What:** `{{env:HOME}}` reads the shell environment, opt-in through `shell_env = true`, so a collection can't read your environment unless you allow it.
- **Code:** one more scope in `vars.rs`.

---

## 5. Import and export

### 5.1 Postman (M)
- **Status:** done. Also imports a collection by its Postman link or id through the Postman API (`postman_api_key`), whole or one folder or request of it.
- **What:** `i` in the sidebar (and `curst import`) also reads Postman v2.0 and v2.1 collections and Postman environment exports:
  - folders, requests, auth (as inherited auth where Postman inherits), variables, and environments;
  - `{{var}}` already matches curst's syntax;
  - credentials found become secrets, as with OpenAPI.
- **Code:** `curst-core/src/postman/`, built like `openapi/convert.rs`, producing a `Bundle` and reusing `bundle::fill`.

### 5.2 Bruno (M)
- **What:** a `.bru` file or a Bruno collection folder with its environments. Same pattern as Postman, with a small `.bru` parser.

### 5.3 Export to other formats (S)
- **Keys:** `C` copies as curl today. Shift+C opens a list: curl, HTTPie, Python `requests`, JavaScript `fetch`. Variables stay `{{name}}`.

---

## 6. Headless and automation

### 6.1 `curst run` for folders and collections (M)
- **Commands:**
  - `curst run Shop/orders` runs every request in the folder, in sidebar order;
  - `--workflow "Log in"` runs a workflow;
  - `--bail` stops at the first failure.
- **Output:** a line per request (`POST create  201  84 ms`) on stderr, `--json` for one object with all of them, and exit code 1 if any answered 4xx or 5xx.
- **Code:** `cli/run.rs` loops over the requests; workflows reuse `app/workflow.rs` through a headless driver.

### 6.2 Assertions (M)
- **What:** a request can list checks, such as `status == 200`, `$.id exists` or `header content-type contains json`.
- **Where they run:** `curst run` reports passed and failed checks; in the TUI the response title shows `✓ 3` or `✗ 1`.
- **On disk:** `[[checks]]` in the request file, using the JSONPath from 2.5.

### 6.3 Remote control (L)
- **Commands:** `curst remote send <request>`, `open`, `env <name>`, `save` and `response` drive a running curst over a user-only Unix socket (a named pipe on Windows). They print as `curl -i` does, or `--json`.
- **Turning it on:** `remote_control = true`, opt-in.
- **Code:** a listener thread in the runtime that turns socket messages into `Action`s. The socket is created `0600` and never listens on the network.

### 6.4 A skill for coding agents (S)
- **What:** a documented skill (Claude Code and others) built on `curst run` and `curst remote`, so an agent can call your APIs with your environments while you watch.
- **Where:** it ships in `docs/agents/`.

---

## 7. More protocols and auth

### 7.1 GraphQL (M)
- **Choosing it:** the method row cycles GET, POST… plus a GraphQL kind. GraphQL shows **Query** and **Variables** tabs, both edited like the body, with an operation name field.
- **Sending:** it's sent as a JSON POST. Errors inside a 200 make the response title show "GraphQL errors".
- **Import:** OpenAPI doesn't cover GraphQL. A later step could read the schema through introspection, for completion.

### 7.2 Digest auth (S)
- **What:** one more auth type (user, password), done by libcurl's digest support.

### 7.3 OAuth 2.0 (L)
- **What:** an auth type with authorization code + PKCE (opens the browser, with a localhost callback) and client credentials.
- **Tokens:** they go to the secret store with refresh, and refresh before expiry. Collections and folders can set it and requests inherit it.

### 7.4 WebSocket (L)
- **What:** a `ws://` or `wss://` URL turns the response pane into a session: connect and disconnect, a timestamped message log, and a send box for text, JSON or base64 binary.
- **Code:** libcurl's WebSocket API, on a worker thread.

### 7.5 gRPC (L)
- **What:** methods found through reflection or `.proto` files, JSON messages, streaming, metadata, and export as grpcurl.
- **Size:** the largest item; it needs a protobuf runtime, and libcurl doesn't speak gRPC. Last, and only if wanted.

---

## Order to build

| Step | Items | Why first |
|---|---|---|
| 1 | 1.1 duplicate, 1.2 dynamic variables, 2.2 find, 2.4 pager/editor, 3.2 search, 3.6 themes, 7.2 Digest | small, visible, low risk |
| 2 | 1.3 multipart/file, 1.4 Options tab, 1.6 cookies, 2.1 highlighting | the most common requests from API clients |
| 3 | 2.7 history, 2.5 JSON tree, 2.3 selection | daily response work |
| 4 | 6.1 run folders, 6.2 assertions, 5.1 Postman | CI and migrating teams |
| 5 | 3.1 jump mode, 3.3 preview tabs, 3.4 layouts, 3.5 reload, 1.7–1.9 | navigation polish |
| 6 | 7.1 GraphQL, 7.3 OAuth 2.0, 4.1–4.2, 5.2–5.3, 1.5, 2.6, 2.8 | broader reach |
| 7 | 6.3–6.4 remote control and agents, 7.4 WebSocket, 7.5 gRPC | large, opt-in |

Each step is its own branch and release, planned in detail when it starts.

## Verification (each item)

- unit tests in `curst-core` for the model, files and protocol;
- app tests driven through `update()` for keys and modes, in both presets;
- snapshots for new views;
- for network features, integration tests against `httpmock` in `crates/curst-core/tests/http.rs`;
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` clean;
- a manual pass in Warp before each release.
