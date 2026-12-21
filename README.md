<p align="center">
  <img src="assets/flexypad.png" width="96" alt="FlexyPad icon">
</p>

<h1 align="center">FlexyPad</h1>

A fast, lightweight desktop text editor inspired by Notepad++.
Built with Rust and [gpui-kit](https://github.com/longbridge/gpui-kit) (GPUI + gpui-component),
with tabbed multi-pane editing, syntax highlighting, encoding support, session recovery, and an optional AI assistant.

[Project website](https://flexypad.app) · [Latest release](https://github.com/ambyte/flexypad/releases/latest)

<p align="center">
  <img src="assets/screenshots/flexypad-collage.webp" width="710" alt="Three overlapping FlexyPad windows showing the editor in light and dark themes and a rendered Markdown preview">
</p>

The project targets Windows 10/11, macOS, and Linux. The build instructions below include
Windows-specific prerequisites; other platforms also require GPUI's native build dependencies.

## ✨ Features

### 📂 Files, tabs, and groups

- 📄 **Open multiple files** from the file dialog, by dropping them onto the window, or through command-line
  arguments. Launching FlexyPad again activates the existing window and opens any supplied files.
  Launch requests use private local IPC (a named pipe on Windows, a Unix-domain socket on macOS and Linux),
  with no TCP listening port. Unrecognized or malformed IPC requests are ignored.
- 📌 **Reorder and pin tabs**, with either a scrollable single-row tab bar or multiple rows.
  Pinned tabs are protected from bulk-close operations and require confirmation when closed individually.
- 🗂️ **Organize tabs into named, colored groups.** Collapse or expand groups, move tabs between them,
  drag whole groups, or ungroup them without closing their files.
- 📥 **Drop folders** to scan their subfolders for supported text files, confirm the selection, and open
  the files in groups named after the dropped folders. Hidden directories, dependency folders such as
  node_modules, symbolic links, and files larger than 64 MiB are skipped. Each drop opens at most 200 files.
- 🖱️ **Tab context menus** provide bulk closing, file-manager reveal, and full-path copying.
- 🧭 **Sidebar** with open and recent files, plus a toolbar for common actions.
- 🔄 **Session recovery** restores open tabs, pane layout, and backed-up unsaved documents after restarting.
  Closing the window preserves unsaved work without a save prompt; closing an individual modified tab
  asks whether to save, discard, or cancel.
- 💾 **In-place saves for existing documents** preserve file identity, attributes, permissions, creation time,
  and hard or symbolic links rather than replacing the file. New files and application data use a
  temporary-file-and-rename write strategy, with a direct-write fallback if renaming fails.
- 🔔 **External-change detection** warns before overwriting a file changed by another program and offers
  to reload externally modified files or keep the editor contents.
- 🛡️ **Encoding checks** refuse a save when the selected encoding cannot represent the document's characters.

### 🪟 Multi-pane workspace

- **Arrange documents side by side or above and below one another** using resizable Dock panes.
  Move a tab into a new pane on the right or below, move it to the next existing pane, or drag it
  between panes. Dropping a tab near a pane's edge creates a split; dropping it in the center joins
  that pane's tabs. The **View** menu and tab context menus expose the pane commands.
- **Each pane has its own selected tab.** Click an editor, Markdown preview, comparison, or AI panel
  to make its document the target of the shared toolbar, menus, status bar, and keyboard commands.
  Opening an already-open file activates its existing tab and pane instead of creating a duplicate.
- **Moves preserve editing state:** the document keeps its text, undo history, caret, scroll position,
  and document-owned AI chat/review state. A move does not duplicate the document or create another editor.
- **Tab navigation, close others/left/right, pin ordering, and comparison with the left tab are pane-local.**
  **Save All** remains global. Single-row scrolling and multi-row tabs work within each pane, with
  wrapped rows sized to that pane's actual width.
- **Colored groups stay together within one pane.** Dragging a group header transfers the whole group;
  moving an individual tab to another pane removes it from its former colored group.
- **Empty source panes collapse automatically.** Moving to a new pane is disabled when the source has
  only one tab. Closing the last document overall creates a new untitled tab. Closing modified or pinned
  tabs still uses the normal confirmation workflow; moving tabs never discards changes.
- **Pane layout and the focused document are restored with the session.** Documents and unsaved backups
  recover first, then the layout is linked to those documents. Missing, damaged, or incompatible layout
  metadata falls back to one pane without blocking document recovery. Comparison tabs and AI chats are
  not restored.

### ✏️ Editing and text tools

- 🌈 **Syntax highlighting for roughly 200 languages**, powered by syntect. The language is detected from
  the filename and can be changed through a searchable status-bar picker.
- 🔤 **Encoding detection and conversion:** UTF-8 with or without BOM, UTF-16 LE/BE, Windows-1251/1252,
  KOI8-R, IBM866, GBK, Big5, Shift_JIS, and EUC-KR. Reopen a file with another encoding or choose
  a different encoding for the next save.
- ↩️ **CRLF, LF, and CR line endings**, detected on opening and selectable from the status bar.
- 🔍 **Find and replace** within the current document, go to line or line and column, and select all
  occurrences with multiple cursors. The find/replace panel belongs to one document and closes when
  command focus changes to another document, including in another pane.
- 🪄 **Formatting** for JSON, XML, HTML, Caddyfile, and YAML. Caddyfile formatting follows the style of
  the Caddy formatter; YAML formatting uses two-space indentation while preserving comments and block text.
- 💬 **Toggle comments** for most highlighted languages that support comments.
- 🎯 **Selected-text and matching-bracket highlighting.** Repeated text is highlighted only when you
  select it. For one or two characters, both the selection and its matches must be standalone
  (no adjacent letters, digits, or underscores). Selections of three or more characters also match
  inside words. Selection matches and Find results are marked on the scrollbar.
- ⚖️ **File comparison** in a separate tab: compare the current document with its left neighbor in the same pane or with
  its saved version on disk, using side-by-side or unified views.
- 📐 Word wrap, line numbers, visible whitespace, and zoom controls.

### 🧰 Tools menu

The separate **Tools** menu groups four workflows:

- **File and system:** open a terminal in the file's folder, reveal the file, copy its full path,
  name or folder, copy a full UNC path (resolving Windows mapped network drives), open the saved
  file with its default application, run a saved script, or inspect document properties.
  Path-dependent commands are disabled for untitled documents. Windows prefers Windows Terminal
  and falls back to a new command-prompt console. Script execution supports PowerShell, batch,
  Python, and JavaScript through installed interpreters; it requires confirmation and never saves
  unsaved edits or bypasses PowerShell execution policy. Batch scripts require Windows.
- **Line operations:** ascending/descending, ignore-case and natural sorting; remove duplicate or
  whitespace-only lines; trim trailing whitespace; join, reverse or shuffle lines; convert tabs and
  spaces using four-column tab stops. Spaces-to-tabs conversion changes leading indentation only.
- **Case and naming:** uppercase, lowercase, title case, inverted case, and camel, snake, kebab,
  Pascal and constant naming styles. Naming styles are converted independently on each line.
- **Hashes:** MD5, SHA-1, SHA-256 and CRC32, with a result dialog and **Copy** button. Selection
  hashes use the selected editor text as UTF-8 with normalized LF line endings, without a BOM;
  file hashes stream the exact saved bytes, including their original encoding, BOM and line endings.
  MD5, SHA-1 and CRC32 are for compatibility/checksums, not security-sensitive verification.

Text transformations affect exactly the selection, or the whole document when no text is selected.
They are undoable and do not save the file. Expensive transformations, file hashing, disk metadata
and process launches run on background workers; stale transformation results never overwrite newer
text or a changed selection. Properties show saved-file size/dates separately from current editor
line, whitespace-delimited word and Unicode-character counts.

### 📝 Markdown

- 👁️ Switch between source, split source/preview, and preview-only modes.
- 🖼️ Display images from local paths relative to the document, HTTP(S) URLs, and embedded data URLs.
- 🔗 Open local text-file links in FlexyPad; open other links with the browser or the associated system application.
- 🖱️ Use the editor context menu to open a link or file path under the mouse, including paths with line numbers.

### 🎨 Appearance and localization

- 🌓 **Light, dark, or system appearance**, with additional color schemes from the gpui-kit theme collection.
  The collection downloads in the background on first launch; a failed download is retried on a later launch.
- 🌍 **12 interface languages:** English, Russian, Italian, French, German, Brazilian Portuguese, Ukrainian,
  Polish, Japanese, Simplified Chinese, Korean, and Spanish.
- 🔄 Switch the interface language without restarting through **View → Interface Language**.
  The default follows the system language, falling back to English for unsupported languages.
  Portuguese variants use the Brazilian translation; Chinese variants use Simplified Chinese.
- ℹ️ Built-in GPUI Kit components also use the Spanish, French, and Ukrainian translations shipped
  in GPUI Kit 1.0. They fall back to English for German, Polish, and Korean; FlexyPad's own menus,
  dialogs, and messages are translated in all 12 interface languages.

## Help and updates

The **Help** menu opens the [program website](https://github.com/ambyte/flexypad), a keyboard
shortcut reference, an update check, and **About FlexyPad**. The shortcut reference reads the
current key bindings, including platform and keyboard-layout differences. About shows the embedded
application icon, version, author **Sergey Gulyaev**, and the **Apache License 2.0** license with a
[link to its full text](https://github.com/ambyte/flexypad/blob/main/LICENSE). The dialog also links to
the program website; library details remain in this README rather than in the About window.

FlexyPad checks the latest published stable GitHub release once at startup and through
**Help → Check for updates**. Tags use semantic versions such as **v0.1.0**. Drafts and prereleases
are ignored. Velopack packages download newer versions in the background, using delta packages
when available, and offer **Restart and update** when ready. FlexyPad writes and verifies the
session backups before handing off to the updater; changing documents during that flush postpones
installation. Windows installer/portable, macOS PKG/portable, and Linux AppImage support this flow.
DEB, RPM and standalone builds retain the browser-based release notification. Startup checks are
silent when no update is available or the network is unavailable; manual checks report their result
or an error. No update is installed without confirmation.

## 🤖 AI assistant

AI support is enabled in the default build. Open the panel beside the current document with **Ctrl+I**
(**Cmd+I** on macOS), the View menu, the tab context menu, or the toolbar.

### 🧠 Providers and models

Open **View → Agent Settings…** to add a provider and select the models available in chat.
Providers include OpenAI, Anthropic, Gemini, OpenRouter, DeepSeek, Mistral, local servers such as
Ollama and llama.cpp, and custom OpenAI-compatible endpoints. The available provider list comes from Rig.
Models can be selected from the provider's searchable catalog or added by identifier.

API keys are stored in the operating system's credential store: Windows Credential Manager,
macOS Keychain, or Secret Service on Linux. If that store is unavailable, file-based storage is
available **only with explicit consent**. Provider settings do not contain API keys.

### 💬 Ask and Agent modes

- ❓ **Ask** answers questions about the current file. Built-in tools can read and search its working copy
  but cannot edit it.
- 🛠️ **Agent** can edit a working copy of the current file. Proposed changes are shown as a diff for review.
  **Apply** updates the editor as one undoable action and marks the document as modified; it does not
  save the file to disk. Use **Ctrl+S** to save. **Discard** rejects the proposed changes.
  The editor text remains unchanged until you apply the proposal.
- 🎛️ Mode and model selectors sit below the message input. Drag the panel divider to resize it.
- 🗨️ Chats belong to individual tabs. History is lost when a tab closes and is not restored between launches.
  Moving the tab between panes keeps its chat, panel size, and pending change review.

🔒 **Privacy:** requests include the current file's text and conversation context. Use a provider you trust
with that content. MCP tools can access resources beyond the current document, even in Ask mode.

### 🔐 ChatGPT / Codex subscription sign-in

1. In **Agent Settings**, choose **ChatGPT (Codex)** when adding a provider.
2. Choose browser sign-in and complete authentication. No API key is required.
   If browser sign-in is unavailable, choose device-code sign-in and follow the displayed instructions.
   You can cancel the wait; closing settings also cancels an unfinished sign-in.
3. Select models from the subscription's catalog, then choose one in chat.
   If catalog loading fails, retry or enter a model identifier manually.

This connection uses your ChatGPT subscription's access and limits, not separate OpenAI API billing.
It connects directly through Rig: Codex CLI is not required, and its saved credentials are not read.
OAuth tokens are stored separately from provider settings and refreshed automatically before requests.
File-based fallback storage requires explicit consent.

If access expires or is revoked, sign in again from the provider's settings. Removing the provider deletes
its locally stored FlexyPad tokens, but does not revoke the session at OpenAI or delete your account.
Use your OpenAI account's security settings to revoke access.

### 🔌 MCP tools

Configure MCP servers in the JSON editor in **Agent Settings → MCP**. Both local standard-input/output
servers and Streamable HTTP servers are supported. The connection status appears above the editor;
hover over an error indicator to see the reason for a failed connection.

For example, to add DuckDuckGo search:

```json
{
  "mcpServers": {
    "ddg-search": {
      "command": "uvx",
      "args": ["duckduckgo-mcp-server"]
    }
  }
}
```

Install [uv](https://docs.astral.sh/uv/getting-started/installation/) first and ensure its command-line
tools are available on the application's executable search path. Saving the MCP configuration starts
the server automatically. The first launch downloads the package and requires internet access.
Once connected, ask the assistant to find documentation relevant to the file in the current tab.

Configuration is stored in [`mcp.json`](src/ai/config.rs). **Saving replaces the complete server
configuration**, so merge this example with existing entries rather than overwriting them.
An empty editor restores an empty server template, not an example server.

⚠️ **Only connect trusted MCP servers.** Their tools can act outside the current file, including in Ask mode.
Environment variables and HTTP headers entered in the MCP configuration are stored as plain text,
unlike provider API keys in the system credential store.

## ⌨️ Keyboard shortcuts

The table lists Windows/Linux shortcuts. On macOS, application commands generally use **Cmd** instead
of **Ctrl**, but tab navigation keeps **Ctrl+Tab / Ctrl+Shift+Tab** and **Ctrl+PageDown / Ctrl+PageUp**;
word wrap remains **Alt+Z**, and pane focus uses **F6 / Shift+F6** on all platforms.
Classic Insert-based clipboard shortcuts are not bound on macOS.

| Action | Shortcut |
| --- | --- |
| New / Open | Ctrl+N / Ctrl+O |
| Save / Save As / Save All | Ctrl+S / Ctrl+Shift+S / Ctrl+Alt+S |
| Close tab | Ctrl+W |
| Next / previous tab in the current pane | Ctrl+Tab / Ctrl+Shift+Tab, or Ctrl+PageDown / Ctrl+PageUp |
| Move tab to a new pane right / below | Ctrl+Alt+Right / Ctrl+Alt+Down |
| Move tab to the next existing pane | Ctrl+Alt+M |
| Focus next / previous pane | F6 / Shift+F6 |
| Merge all panes | Ctrl+Alt+Shift+M |
| Find / Replace | Ctrl+F / Ctrl+H |
| Go to line or line:column | Ctrl+G |
| Select all occurrences | Ctrl+Shift+L |
| Toggle comment | Ctrl+/ |
| Format document | Ctrl+Alt+L |
| Compare with left tab / saved file | Ctrl+Alt+D / Ctrl+Shift+D |
| Cycle Markdown source → split → preview | Ctrl+Shift+V |
| Toggle word wrap | Alt+Z |
| Toggle sidebar | Ctrl+B |
| Toggle AI panel | Ctrl+I |
| Toggle light/dark appearance | Ctrl+Alt+T |
| Zoom in / out / reset | Ctrl+= / Ctrl+- / Ctrl+0 |
| Classic copy / paste / cut | Ctrl+Insert / Shift+Insert / Shift+Delete |

## 🚀 Build and run

### 📋 Prerequisites

- **Rust 1.100.1 or newer**, using the stable toolchain, for GPUI Kit 1.0 (with or without AI).
  The project uses Rust edition 2024. Development tests also depend on Rig, even when the application
  is built without its default features.
- **Windows:** the MSVC Rust toolchain, Visual Studio Build Tools with the C++ workload, and the
  Windows 10/11 SDK. GPUI uses DirectX; no extra graphics runtime installation is needed.
- **macOS / Linux:** the native toolchain and platform libraries required by
  [gpui-kit](https://github.com/longbridge/gpui-kit). Windows SDK and Visual Studio requirements
  apply only to Windows.

Run these commands from the repository root:

```sh
# Run an optimized build, optionally opening files.
cargo run --release
cargo run --release -- notes.txt example.rs

# Build with the AI assistant (default), or without it.
cargo build --release
cargo build --release --no-default-features
```

The Windows release executable is [`target/release/FlexyPad.exe`](target/release/FlexyPad.exe).
The first GPUI build can take around 10 minutes, depending on hardware and caches;
subsequent builds are incremental. Use release builds when evaluating speed or memory usage.

Command-line arguments are file paths. Quote paths containing spaces; relative paths are resolved
against the launching process's working directory. Unknown options are rejected. Use `--` before
a filename beginning with a dash, for example `FlexyPad.exe -- -notes.txt` on Windows.
With no file arguments, a subsequent launch simply activates the running window.

### ✅ Development checks

```sh
cargo check
cargo fmt --check
cargo clippy -- --deny warnings
cargo test

# Also verify shared editor and pane code without the AI feature.
cargo check --no-default-features
cargo test --no-default-features

# Include test targets in lint checks.
cargo clippy --all-targets -- --deny warnings
cargo clippy --no-default-features --all-targets -- --deny warnings
```

Tests cover text/file helpers, formatting, session handling, single-instance IPC, AI working-copy logic and agent behavior,
and headless UI interactions. Pane tests exercise native drag/drop, keyboard splits and focus,
preservation of editor identity and undo history, Save routing, canceled close, group/pin transfers,
multi-row width calculation, and recovery with valid or broken layouts. Test builds isolate configuration
writes from the user's real settings and session. UI tests still require the platform's native build
dependencies; headless tests do not replace visual review or release-memory measurements.

## 🗃️ Data storage

FlexyPad stores its data in a **FlexyPad** subdirectory of the user's configuration directory:

| Platform | Default location |
| --- | --- |
| Windows | %APPDATA%\FlexyPad |
| macOS | Library/Application Support/FlexyPad inside the user's home directory |
| Linux | $XDG_CONFIG_HOME/FlexyPad, or .config/FlexyPad inside the user's home directory |

| Data | Purpose |
| --- | --- |
| [`settings.json`](src/settings.rs) | Interface language, appearance, color scheme, editor/view options, zoom, and recent files |
| [`session.json`](src/session.rs) | Open documents, pinning, groups, caret positions, optional versioned pane layout, and focused document |
| [`backups/`](src/session.rs) | Backups of unsaved document contents |
| [`themes/`](src/themes.rs) | Downloaded color schemes |
| [`ai.json`](src/ai/config.rs) | AI providers, selected models, and default mode; no provider secrets |
| [`mcp.json`](src/ai/config.rs) | MCP server configuration, including any plain-text environment variables or headers |
| [`secrets.json`](src/ai/secrets.rs) | Optional fallback credential storage, used only with consent |

The links above point to the implementation responsible for each runtime file or directory.

## ⚠️ Scope and limitations

- Files larger than **64 MiB** require confirmation; files larger than **512 MiB** and binary files are refused.
- There is no plugin system and no project-wide or folder-wide search: find/replace operates within a document.
- Panes arrange distinct document tabs, not duplicate views of the same document. There is no pane-maximize
  command. Comparison tabs and AI chat histories are not restored with the session.
- Syntax highlighting uses syntect, not a syntax tree. Code folding is bracket-based rather than syntax-aware.
- Network access is used for GitHub update checks, theme downloads, remote Markdown images, remote AI providers, and network-backed
  MCP tools. Local editing does not require an AI provider.

## 📚 Libraries used

The tables below list direct dependencies and their roles. Versions are the requirements declared in
[`Cargo.toml`](Cargo.toml), not exact resolved versions; [`Cargo.lock`](Cargo.lock) records the resolved
dependency graph, including transitive libraries.

### 🖥️ Interface and text editing

| Library | Version | Used for |
| --- | --- | --- |
| [gpui-kit](https://crates.io/crates/gpui-kit) | ~1.0.0 | GPU-accelerated desktop UI, editor, Dock panes, components, Markdown rendering, themes, and diff views |
| [two-face](https://crates.io/crates/two-face) | 0.5.3 | Syntax collection used to populate the language list, matching the editor's highlighting collection |
| [encoding_rs](https://crates.io/crates/encoding_rs) | 0.8 | Encoding and decoding legacy character sets |
| [chardetng](https://crates.io/crates/chardetng) | 1 | Automatic character-encoding detection |
| [similar](https://crates.io/crates/similar) | 3 | Line-based differences for file comparison |

GPUI Kit 1.0 uses official GPUI 0.3.0 as its default backend. Syntax highlighting uses
[syntect](https://crates.io/crates/syntect) through gpui-kit, rather than a
direct dependency. The two-face collection uses its pure-Rust fancy-regex backend; tree-sitter and
the Oniguruma backend are intentionally not enabled.

### 🧰 Data, networking, and utilities

| Library | Version | Used for |
| --- | --- | --- |
| [serde](https://crates.io/crates/serde) / [serde_json](https://crates.io/crates/serde_json) | 1 / 1 | Serialization of settings, sessions, and AI/MCP configuration |
| [dirs](https://crates.io/crates/dirs) | 7 | Platform-specific configuration and document directories |
| [interprocess](https://crates.io/crates/interprocess) | 2.4.11 | Local IPC for single-instance activation and file forwarding |
| [windows-sys](https://crates.io/crates/windows-sys) / [widestring](https://crates.io/crates/widestring) | 0.61 / 1 | Windows user and session identification, native pipe security descriptors |
| [libc](https://crates.io/crates/libc) | 0.2 | Unix user identification and safe lock-file opening |
| [ureq](https://crates.io/crates/ureq) | 3 | HTTP client for remote Markdown images and GitHub update checks |
| [Velopack](https://crates.io/crates/velopack) | 1.2.161 | Background application updates and restart handoff |
| [data-url](https://crates.io/crates/data-url) | 0.3 | Decoding embedded image data URLs |
| [sys-locale](https://crates.io/crates/sys-locale) | 0.3 | Detecting the system interface language |
| [futures](https://crates.io/crates/futures) | 0.3 | Asynchronous utilities and stream handling |
| [anyhow](https://crates.io/crates/anyhow) | 1 | Application-level error handling |
| [semver](https://crates.io/crates/semver) | 1 | Comparing installed and published release versions |
| [heck](https://crates.io/crates/heck) | 0.5 | Unicode-aware title and identifier naming styles |
| [rand](https://crates.io/crates/rand) | 0.10 | Shuffling document lines |
| [md-5](https://crates.io/crates/md-5), [sha1](https://crates.io/crates/sha1), [sha2](https://crates.io/crates/sha2) | 0.11 | Streaming MD5, SHA-1 and SHA-256 hashes |
| [crc32fast](https://crates.io/crates/crc32fast) | 1 | Streaming CRC32 checksums |
| [chrono](https://crates.io/crates/chrono) | 0.4 | Local timestamps in document properties |

### 🤖 AI, MCP, and credential storage

These dependencies belong to the optional **ai** feature, enabled by default. A normal build with
**--no-default-features** excludes them; development tests also use Rig separately.

| Library | Version | Used for |
| --- | --- | --- |
| [rig](https://crates.io/crates/rig) | 0.47 | Model providers, streaming agent runs, tool calls, and ChatGPT/Codex OAuth integration |
| [rmcp](https://crates.io/crates/rmcp) | 3.15.0 | MCP client and local-process / Streamable HTTP transports |
| [tokio](https://crates.io/crates/tokio) | 1 | Dedicated asynchronous runtime for AI and MCP work |
| [process-wrap](https://crates.io/crates/process-wrap) | 11.1.0 | Managing local MCP server processes and their process trees |
| [http](https://crates.io/crates/http) | 1 | HTTP header types for MCP transport configuration |
| [regex](https://crates.io/crates/regex) | 1 | Regular-expression searches in the agent's working copy |
| [keyring-core](https://crates.io/crates/keyring-core) | 1 | Common interface for storing provider credentials |
| [windows-native-keyring-store](https://crates.io/crates/windows-native-keyring-store) | 1 | Windows Credential Manager backend |
| [apple-native-keyring-store](https://crates.io/crates/apple-native-keyring-store) | 1 | macOS Keychain backend |
| [zbus-secret-service-keyring-store](https://crates.io/crates/zbus-secret-service-keyring-store) | 1 | Secret Service backend on Linux and other supported Unix systems |
| [windows](https://crates.io/crates/windows) | 0.101 | Windows process flags for launching MCP servers without console windows |

Only the credential backend and system bindings for the target platform are compiled. Rig's default
features are disabled: FlexyPad integrates the agent directly rather than using a separate CLI launcher.

### 🔧 Build and test support

- [embed-resource](https://crates.io/crates/embed-resource) **3** embeds the application icon into the
  Windows executable during the build.
- gpui-kit's test-support feature provides headless UI interaction testing.
- Rig's test-utils feature provides scripted completion models for agent tests.

## 🏗️ Project layout and contribution notes

Read [`AGENTS.md`](AGENTS.md) before making changes. The project-specific guides cover architecture,
text-file safety, UI/UX, and build verification; vendored gpui-kit guides document framework APIs and design rules.

| Area | Entry points |
| --- | --- |
| Project website and deployment | [`website/`](website/), [`assets/screenshots/`](assets/screenshots/), [Pages workflow](.github/workflows/pages.yml) |
| Application startup and keyboard actions | [`src/main.rs`](src/main.rs), [`src/actions.rs`](src/actions.rs) |
| Single-instance IPC and command-line file paths | [`src/instance.rs`](src/instance.rs), [`src/instance/`](src/instance/) |
| Root view and feature-specific UI | [`src/app/mod.rs`](src/app/mod.rs) and the other modules in [`src/app/`](src/app/) |
| Tabs and groups | [`src/app/tabs.rs`](src/app/tabs.rs), [`src/app/tab_bar.rs`](src/app/tab_bar.rs), [`src/app/tab_groups.rs`](src/app/tab_groups.rs), [`src/tab_groups.rs`](src/tab_groups.rs) |
| Document panes, layout, focus, and pane workflows | [`src/app/dock.rs`](src/app/dock.rs), [`src/app/dock/`](src/app/dock/), [`src/app/tab_bar/panes.rs`](src/app/tab_bar/panes.rs) |
| Documents, encodings, and file I/O | [`src/document.rs`](src/document.rs), [`src/encoding.rs`](src/encoding.rs), [`src/files.rs`](src/files.rs) |
| Sessions, layout recovery, and settings | [`src/session.rs`](src/session.rs), [`src/session/dock.rs`](src/session/dock.rs), [`src/settings.rs`](src/settings.rs), [`src/app/hot_exit.rs`](src/app/hot_exit.rs) |
| Formatting and comparison | [`src/format.rs`](src/format.rs), [`src/format/`](src/format/), [`src/compare.rs`](src/compare.rs), [`src/app/compare.rs`](src/app/compare.rs) |
| Markdown, links, and images | [`src/markdown.rs`](src/markdown.rs), [`src/links.rs`](src/links.rs), [`src/http.rs`](src/http.rs), [`src/app/content.rs`](src/app/content.rs) |
| AI runtime, providers, OAuth, tools, and MCP | [`src/ai/`](src/ai/) |
| AI chat, review, and settings UI | [`src/app/agent_chat.rs`](src/app/agent_chat.rs), [`src/app/agent_panel.rs`](src/app/agent_panel.rs), [`src/app/agent_settings.rs`](src/app/agent_settings.rs) |
| Localization and themes | [`src/i18n.rs`](src/i18n.rs), [`locales/`](locales/), [`src/themes.rs`](src/themes.rs) |
| Dependency versions and feature flags | [`Cargo.toml`](Cargo.toml) |

Keep document I/O off the UI thread, preserve unsaved data, avoid retaining extra copies of document text,
and put new interface strings in every localization. Framework API usage should be checked against the
vendored guides rather than guessed.
