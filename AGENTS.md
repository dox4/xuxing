# AGENTS.md

## 1. Project Overview

**xuxing** — a macOS keyboard debounce daemon that intercepts key events via Core Graphics event taps and drops shaky/bouncing key presses. A Rust port of the Unshaky concept.

- **Language**: Rust (edition 2024)
- **Platform**: macOS only (Core Graphics + CFRunLoop)
- **Dependencies**: `core-graphics 0.25`, `core-foundation 0.10`, `serde 1`, `toml 1`, `tracing 0.1`, `tracing-subscriber 0.3`, `tracing-appender 0.2`, `signal-hook 0.4`, `anyhow 1`

## 2. Project Structure Map

| Directory | Purpose | Local Documentation |
|-----------|---------|---------------------|
| `src/main.rs` | Entry point: event tap setup, signal handling, CFRunLoop | – |
| `src/config.rs` | TOML config load/save at `~/.xuxing/config.toml` | – |
| `src/filter.rs` | Core bounce-detection logic (per-key state machine) | – |
| `src/logger.rs` | tracing + tracing-appender non-blocking file logger | – |

## 3. Build & Development Commands

```bash
# Build (debug)
cargo build

# Build (release)
cargo build --release

# Run (requires Accessibility permission in System Preferences)
cargo run

# Check compilation without producing binary
cargo check

# Lint
cargo clippy

# Format
cargo fmt
```

## 4. Testing Instructions

```bash
# Run all tests
cargo test

# Run a specific test
cargo test <test_name>

# Run tests with output
cargo test -- --nocapture
```

There are currently no unit tests in the project. The filter logic in `src/filter.rs` is the primary candidate for testing.

## 5. Git Workflow

- Branch prefix: `feat/*`, `fix/*`, `chore/*`
- Commit format: `<type>(<scope>): <description>`
- Common scopes: `filter`, `config`, `main`, `logger`

## 6. Code Style Guidelines

- Use `anyhow::Result` for fallible functions in `main.rs`; use `anyhow::bail!` for early exits.
- Config structs derive `Serialize + Deserialize` with `#[serde(default)]` on optional fields.
- Constants use `const` at module level (see `src/filter.rs:4-10`).
- Mutex-protected shared state uses `Arc<Mutex<T>>` pattern (see `src/main.rs:35-41`).

```rust
// ✅ Use anyhow for main-level error handling
fn main() -> anyhow::Result<()> {
    let config = Config::load(&path)?;
    // ...
    anyhow::bail!("failed to create event tap");
}

// ✅ Derive Serialize/Deserialize with serde defaults, nest in sections
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub delays: HashMap<String, u32>,
    #[serde(default)]
    pub options: Options,
}

// ❌ Don't use unwrap() in production paths — use ? or proper error handling
let tap = CGEventTap::new(...).unwrap(); // will panic on permission denial
```

## 7. Boundaries & Guardrails

### ✅ Always do

- ALWAYS use `anyhow::Result` / `?` for error propagation in `main.rs`
- ALWAYS log state changes (startup, config reload, shutdown) via the `log` crate
- ALWAYS handle `SIGINT`, `SIGTERM`, and `SIGHUP` signals
- ALWAYS create the config directory and write a default config if none exists

### ⚠️ Ask first

- Changing the config file schema (`Config` struct fields) — this affects all existing `~/.xuxing/config.json` files
- Modifying the bounce-detection algorithm in `filter.rs` — subtle timing changes can break keyboard behavior
- Adding new dependencies to `Cargo.toml`

### 🚫 Never do

- NEVER commit `Cargo.lock` changes without corresponding `Cargo.toml` changes
- NEVER hardcode paths — use `~/.xuxing/` via `std::env::var("HOME")`
- NEVER remove the `SIGHUP` config-reload handler — it is the only way to change config without restarting
- NEVER add platform-specific code without `#[cfg(target_os = "macos")]` guards (if cross-platform support is ever added)

## 8. Related Documentation

- `README.md` (if present): project overview and usage
- Unshaky (upstream inspiration): per-key debounce concept
- [Core Graphics Event Tap docs](https://developer.apple.com/documentation/coregraphics/quartz_event_services)
