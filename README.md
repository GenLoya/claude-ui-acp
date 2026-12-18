# Claude UI

Personal native desktop GUI for Claude Code, built with Rust and [GPUI](https://gpui.rs/). It talks to Claude Code over the Agent Client Protocol (ACP).

## Requirements

- Rust stable (MSVC toolchain on Windows, with Visual Studio C++ build tools and the Windows SDK)
- `git` on PATH
- Claude Code logged in, and the ACP adapter `@agentclientprotocol/claude-agent-acp` (found on PATH as `claude-agent-acp`, or run through `npx`)

## Build and run

```sh
cargo run -p claude-ui      # the app
cargo test -p domain        # fast domain tests
```
