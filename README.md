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
cargo test -p claude-ui     # UI and adapter tests, without opening windows or using quota
cargo test -p claude-ui --test acp_adapter -- --ignored   # two short turns with the real adapter
```

## Locked versions

`gpui-component` pins an exact `gpui` version, so upgrade them together.

| Crate | Version |
| --- | --- |
| `gpui` | 0.3.0 |
| `gpui_platform` | 0.3.0 |
| `gpui-component` | 1.0.0 |
| `agent-client-protocol` | 5.9.0 |

## Spikes

```sh
cargo run -p claude-ui --example editor_spike -- <file.rs>
cargo run -p claude-ui --example acp_spike -- <session-folder> <output-folder> [prompt]   # runs one Claude turn and allows what it asks
cargo run -p claude-ui --example chat_view -- <session-folder> <prompt>   # shows one real turn in the app window and allows what it asks
```

The ACP spike uses `CLAUDE_UI_ACP_ADAPTER` as the adapter path when it is set.
