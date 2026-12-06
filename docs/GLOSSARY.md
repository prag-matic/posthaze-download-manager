# Posthaze Download Manager

Core domain vocabulary for Posthaze Download Manager, a Windows-native multi-connection HTTP/HTTPS download manager with a decoupled Rust engine and GPUI + GPUI Kit desktop UI.

## Language

**Download**:
A user-initiated transfer of a single URL to a target file path, progressing through `Queued`, `Probing`, `Active`, `Paused`, `Completed`, `Failed`, and `Cancelled` states.
_Avoid_: Task, job, transfer

**Segment**:
A contiguous `[start, end)` byte range of a `Download` assigned to at most one `Worker` at a time; a non-range server yields a single unbounded `Segment`.
_Avoid_: Part, range, slice

**Chunk**:
A transient in-memory I/O buffer streamed within a `Segment` before being flushed to disk, never persisted individually.
_Avoid_: Block, packet, frame

**Worker**:
An async execution unit that fetches a single assigned `Segment` over HTTP/HTTPS and streams its `Chunk`s to storage.
_Avoid_: Thread, connection, fetcher

**Checkpoint**:
A persisted record of `Segment` byte progress captured strictly after the corresponding `Chunk`s have been written to disk, used to resume a `Download` after an unexpected termination.
_Avoid_: Savepoint, bookmark, offset log

**Validator**:
Server-supplied resource identity metadata (`ETag`, `Last-Modified`, and `Content-Length`) recorded during `Probing` and re-verified before resuming a `Download`.
_Avoid_: Fingerprint, checksum, cache key

**Queue**:
The ordered collection of `Download`s managed by the engine, admitting `Queued` transfers into `Active` execution in FIFO order up to the configured concurrency limit.
_Avoid_: Pool, backlog, scheduler

**Browser Capture**:
The handoff of an intercepted browser download URL and its session headers from a browser extension through the Native Messaging Host into a `Pre-Flight` probe.
_Avoid_: Sniffing, hook, interception

**Pre-Flight**:
The capability-probing and confirmation step (`Probing` probe + `Add Download` window) executed before a URL is admitted into the `Queue` as a `Download`.
_Avoid_: Preview, staging, pre-check

### Update Channel
The GitHub Releases feed queried by `posthaze-ui` for newer stable SemVer releases (excluding drafts and prereleases).

### Update Signature
An Ed25519 signature (`.sig`) published alongside the Windows installer on GitHub Releases and verified against embedded public keys in `posthaze-ui` before silent installation.

### Integrity Checksum
Post-completion file verification digests (`BLAKE3`, `SHA-256`, `SHA-512`, `SHA-1`, `MD5`, and `CRC32`) computed in a single sequential read pass via `DownloadEngine::compute_file_checksums` and optionally compared against a user-pasted digest or server-supplied `Repr-Digest` / `Content-MD5` header (distinct from HTTP `Validator` metadata used for resume checks).

### Folder History
A deduplicated list of recently confirmed `Download` output directories persisted in SQLite (`folder_history`) and surfaced as one-click quick-pick chips in the `Pre-Flight` window.

### Download Category
A user-customizable routing rule (`DownloadCategory`, persisted in SQLite `download_categories`) pairing normalized file extensions and host/URL wildcard patterns with a destination folder and optional per-category last-selected folder memory (`General` serves as the catch-all fallback).

### Download Workflow
The user-configured admission flow (`DownloadWorkflow`: `Preflight`, `AutoStart`, or `ProgressWindow`) selected globally in `Settings` with optional per-source overrides (`WorkflowSource::BrowserCapture` and `WorkflowSource::ManualAdd`) governing how incoming URLs enter Posthaze.

### Download Progress Window
A dedicated, cascaded per-`Download` desktop window (`DownloadProgressWindow`, deduplicated by `DownloadId`) displaying summary telemetry, live throughput and per-`Segment` status (**Status & Connections**), per-`Download` bandwidth throttling (**Speed Limiter**), post-completion automation (**Options on Completion**), and target path/HTTP metadata/`Integrity Checksum` verification (**Details & Checksums**).
