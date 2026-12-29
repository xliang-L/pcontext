# Testing and local packaging

The workspace contains seven library or binary crates. Leptos and the Tauri desktop application use separate manifests and lockfiles. Run these commands from the repository root with stable Rust, a native compiler and Bash.

## Quick checks

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path crates/pcontext-ui/Cargo.toml -- --check
cargo fmt --manifest-path apps/pcontext-desktop/Cargo.toml -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
rustup target add wasm32-unknown-unknown
cargo clippy --manifest-path crates/pcontext-ui/Cargo.toml --locked --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path apps/pcontext-desktop/Cargo.toml --locked --all-targets -- -D warnings
```

The desktop manifest needs the platform-specific Tauri build prerequisites. On a checkout without a built UI, debug and test builds can emit a warning and serve a diagnostic page. A normal release requires the UI. The first run of the build script prepares Trunk and the WASM toolchain, including wasm-bindgen and wasm-opt. If the installed Rust toolchain reports a future-compatibility warning for the transitive `proc-macro-error2` dependency, use `cargo report future-incompatibilities` inside the UI crate to inspect it.

## Test the delivered software

Use Python 3.9+ on macOS or Linux, Node.js 20+ and a local Chrome or Chromium. The browser suite uses Playwright Core with the browser executable you supply. It does not need a cloud account, a model subscription or actual credentials.

```bash
./scripts/build.sh
python3 tests/cli/smoke.py target/release/pcontext
python3 tests/cli/harnesses.py target/release/pcontext
python3 tests/cli/learning.py target/release/pcontext
python3 tests/cli/connected.py target/release/pcontext
python3 tests/cli/moments.py target/release/pcontext
npm ci --prefix tests/ui --ignore-scripts --no-audit --no-fund
PCONTEXT_TEST_BIN="$PWD/target/release/pcontext" node tests/ui/smoke.mjs
```

The default Chrome path is `/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`. On Linux set `CHROME_BIN` to your browser’s absolute path. Use `PCONTEXT_TEST_OUTPUT` to redirect the screenshots and JSON log from `tests/ui/artifacts/`. Use `PCONTEXT_TEST_CASE=empty`, `experienced`, `model`, `demo`, `transfer`, `catalog`, `learning`, `connected`, `toolDemo`, `memories` or `memoryDemo` to run one profile. When testing the ZIP, point `PCONTEXT_DEMO_LAUNCHER` at the extracted `PContext 体验.command`, `PCONTEXT_TOOLS_LAUNCHER` at `PContext 工具提炼体验.command`, `PCONTEXT_MEMORIES_LAUNCHER` at `PContext 个人记忆体验.command` and `PCONTEXT_TEST_BIN` at their sibling CLI.

- The catalog suite mounts every adapter in one disposable home, checks the 20 CC Switch application IDs, tests every configured stdio binding and detaches all clients. It seeds both TRAE editor files. This tests PContext and its output, independently of the host applications.
- The CLI suite creates a temporary home, runs real child processes and drives a pseudoterminal to check hidden input. It verifies the original instruction bytes after detach, scene scope, project isolation, skill recovery, review decisions, encrypted export and restore.
- Chrome tests the embedded release assets, sign-in, setup, file history, error recovery, keyboard controls, responsive layouts, skills, vault reminders and backup. Intentional invalid sign-ins and stale writes return 401 and 409. The model fixture runs a one-use HTTP service on loopback. It checks consent, source selection, exact quotes, per-suggestion selection, private saves, 503 failure and retry without using the OS keychain. The transfer fixture exercises a second temporary home, wrong passphrase, non-overwrite restore, activation and post-import search and vault unlock.
- The scene cases exercise Chinese names, inline creation, dependency checks, editing without changing grants, stale updates, deleting optional presets, inheritance in real projected files and narrow English layouts. Run one with `PCONTEXT_TEST_CASE=scenes`, `reducedScenes`, `sceneSafety` or `scenePrivacy`. The migration suite also checks locked private references and deleted presets after restore.
- The connected suite uses local executable fixtures to test all three CLI protocols, scene restrictions, stop during verification, reload during extraction or review, stale connections, cross-tool consent, project assignment and safe retries. It never calls a paid service. To test the real client separately, create a disposable connection and use the [single-passage guide](GUIDE.md#use-an-installed-cli) with synthetic data. A passing fixture does not confirm a live account.
- `toolDemo` runs `demo --with-tools` with local client fixtures, checks that the inbox is initially empty, approves a rule, verifies all three disposable instruction files and ends a trial during extraction to verify child cleanup.
- `memories` starts with an empty vault. It exercises a two-photo edit, an explicit message selection, a native protocol fixture, evidence, a recap, actual instruction files, a live stdio MCP approval and lock/unlock. `memoryDemo` visits a disposable timeline, place and year filters, keyboard album navigation, pending examples and per-tool directory preview. The CLI suite checks private defaults, scope, revocation, stale records, locks during native and API calls, independent image copies and an encrypted backup round trip.
- The demo suite checks that sample changes reach both synthetic tools while the regular profile stays untouched. Credentials, external model settings and backup requests are rejected in demo mode. Confirming exit removes only the temporary sample tree.

To test the install path without replacing a normal CLI, run `PCONTEXT_INSTALL_ROOT="$(mktemp -d)" ./scripts/build.sh --install`. This affects only the destination of the PContext binary. Trunk and the WASM Rust target are installed in the usual toolchain if absent.

### Dynamic recall and host events

`tests/cli/learning.py` uses fake model commands in a disposable home. It runs actual PContext processes, including the commands written to both clients' hook files. It covers malformed settings, previews, repeated attach and detach, CLI isolation, exact evidence, incomplete review, project boundaries, feedback, workflow deduplication, failed alternatives, references, approval and cleanup. The core tests cover unrelated tasks and count and token limits.

On a Mac with both clients installed, run `python3 tests/cli/installed_clients.py target/release/pcontext`. This optional probe runs the installed Codex and Claude binaries with disposable homes, synthetic API keys and local HTTP fixtures. It checks native structured extraction, second review, delivery in a Claude request and discovery of all five untrusted Codex events. It expects Codex to skip them before trust. It never approves user hooks. The fixture does not test paid inference, account eligibility or host compliance with advice.

### Optional real-model regression probe

The normal CI suite tests transport and validation with a local HTTP fixture. To evaluate a running model using synthetic conversations and the shipped CLI, start a [loopback model](GUIDE.md#distill-with-a-model) and run the command below. No production sessions, keys or live profile are used.

```bash
python3 tests/cli/model_quality.py target/release/pcontext \
  --endpoint http://127.0.0.1:8080/v1 --model default_model \
  --output /tmp/pcontext-model-results.json
```

The probe runs 24 initial and 12 additional scenarios. It prints disagreements and saves the inputs and full responses for inspection. It checks counts, suggestion kinds, scenes and whether each quote appears verbatim in the input. Both sets were used while refining the prompt. These are regression cases. Read the actual descriptions before drawing conclusions about meaning or general accuracy. Model name, revision, serving stack and generation settings can change the results.

Add `--review` to the model probe to check the second call. For project, workflow and retrieval cases, run the separate replay.

```bash
python3 tests/cli/learning_quality.py target/release/pcontext \
  --endpoint http://127.0.0.1:8080/v1 --model default_model \
  --output /tmp/pcontext-learning-results.json
```

This probe separates thirteen extraction cases from four related and five unrelated retrieval queries, an identically named second repository and three command sequences. The test for a replacement command is intentionally strict. It flags even a deprecated command in the resulting body. Inspect the returned text and source quotes. These examples were used during development.

### Personal memory model checks

```bash
python3 tests/cli/moments_quality.py target/release/pcontext \
  --endpoint http://127.0.0.1:8080/v1 --model default_model \
  --output /tmp/pcontext-memory-results.json
```

The sixteen fictional cases check location, number of events, source quotes and selected details such as a first milestone. Three additional work-inbox previews replay the same inputs to check whether working instructions retain unrelated private details. The recap check follows the references back to the saved entries. The probe sends no photos and does not use existing conversations or API credentials. Inspect disagreements, themes and prose yourself. A second pass by the same model can still miss or misread an event.

### Optional larger-library check

Run `python3 tests/cli/scale.py target/release/pcontext` for a 1,001-document profile with four tool bindings. To compare builds, pass two absolute binary paths. The script alternates run order across three rounds and records five requests per endpoint in each round. It checks scoped search, static budgets and freshness after a separate CLI edit. Measurements cover local HTTP endpoints with a populated index and exclude application startup and rendering. The separate `cold_hook` series times twelve individual CLI processes from start to parsed delivery, including file access, ranking and recording. No absolute timing threshold is enforced.

## macOS app and client checks

```bash
./scripts/package-macos.sh
PACKAGE="$PWD/artifacts/PContext-0.6.0-rc.1-macos-$(uname -m)"
python3 tests/macos/desktop.py "$PACKAGE" "$PWD/artifacts/desktop-checks"
python3 tests/macos/clients.py "$PACKAGE/pcontext"
(cd artifacts && shasum -a 256 -c *.sha256)
```

The package script creates a native app, companion CLI, demo launcher, ZIP, DMG and checksums. It uses an ad-hoc signature. It does not install, publish or notarize anything. Use `TAURI_BIN` for an absolute Tauri CLI path, `PCONTEXT_OUTPUT` for a new output directory, and `PCONTEXT_NO_DMG=1` where disk images are unavailable.

The desktop test starts two isolated sessions, one with an occupied preferred port, another reusing a CLI daemon. It checks authenticated API access, CLI diagnostics, the MCP command written by each host, the desktop stdio entry point and a real window. Accessibility checks target only the test process. They are skipped when access is unavailable. Screenshots are optional and use the test window ID only.

The optional client test uses installed executables in a temporary macOS profile. It additionally denies outbound networking and access to normal client profiles using `sandbox-exec`. Missing clients are reported as skipped. It asks Codex’s app server for its actual MCP tool inventory, asks Claude Code to list its configuration, checks native MCP connections with Gemini CLI, Pi and OpenCode, and asks dsh to compose its Web and headless profiles. Claude Code can skip connecting to a server in an untrusted folder. Gemini CLI receives a process-only trust flag in an empty temporary workspace. No trust is persisted and no model conversation is started.

## Checks that require a separate environment

- Test system credential storage in an expendable OS account. Create a test-only vault, relaunch the signed app and confirm it can unlock again. Repeat with a test provider credential and remove it after use.
- Review scope in each client after reloading it, especially custom profiles, older versions, settings managed by an organization and alternate installation paths.
- Run the platform-specific test matrix before distributing a Windows or Linux desktop build. Manual CI runs can produce macOS artifacts for testing. Public distribution and notarization require a separate release decision.

Keep real profiles out of reproducible tests. `PCONTEXT_HOME` changes the library root only. To isolate external files on macOS or Linux, set a separate `HOME` as well or use `pcontext demo`. Samples and user data must never be checked into the repository.
