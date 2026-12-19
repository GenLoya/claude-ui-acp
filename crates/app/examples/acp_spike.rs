//! Spike (task 1.3): drives the Claude Code ACP adapter through one short turn.
//!
//! Usage: `acp_spike <session-cwd> <output-dir>`
//!
//! Prints every JSON-RPC line and writes `transcript.jsonl` and `quota_status.json`
//! to the output directory. The raw transcript can hold account data and local
//! paths: review it before saving it as a test fixture.

use std::{
    env,
    error::Error,
    fs::{self, File},
    io::Write as _,
    path::PathBuf,
    sync::Mutex,
};

use agent_client_protocol::{
    AcpAgent, AcpAgentConfig, Agent, Client, LineDirection, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
            RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
            TextContent,
        },
    },
};
use serde_json::{Value, json};

/// Configured path, then `claude-agent-acp` on PATH, then `npx` (design §3).
fn adapter() -> AcpAgentConfig {
    if let Some(path) = env::var_os("CLAUDE_UI_ACP_ADAPTER") {
        return AcpAgentConfig::new(PathBuf::from(path));
    }
    let exe = format!("claude-agent-acp{}", env::consts::EXE_SUFFIX);
    let on_path = env::var_os("PATH")
        .and_then(|paths| env::split_paths(&paths).map(|dir| dir.join(&exe)).find(|p| p.is_file()));
    match on_path {
        Some(path) => AcpAgentConfig::new(path),
        None => AcpAgentConfig::new(if cfg!(windows) { "npx.cmd" } else { "npx" })
            .args(["-y", "@agentclientprotocol/claude-agent-acp"]),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let (Some(cwd), Some(out)) = (args.next(), args.next()) else {
        return Err("usage: acp_spike <session-cwd> <output-dir>".into());
    };
    let cwd = std::path::absolute(cwd)?;
    fs::create_dir_all(&cwd)?;
    fs::create_dir_all(&out)?;

    let config = adapter();
    println!("adapter: {} {:?}", config.command().display(), config.arguments());

    let transcript = Mutex::new(File::create(out.join("transcript.jsonl"))?);
    let agent = AcpAgent::new(config).with_debug(move |line, direction| {
        let from = match direction {
            LineDirection::Stdin => "client",
            LineDirection::Stdout => "agent",
            LineDirection::Stderr => return eprintln!("stderr: {line}"),
        };
        println!("{from}: {line}");
        if let Ok(message) = serde_json::from_str::<Value>(line) {
            let mut file = transcript.lock().expect("transcript lock");
            writeln!(file, "{}", json!({ "from": from, "message": message })).expect("write transcript");
        }
    });

    let quota = futures::executor::block_on(
        Client
            .v1()
            .name("claude-ui-spike")
            .on_receive_request(
                async move |_: RequestPermissionRequest, responder, _cx| {
                    responder.respond(RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_notification(
                // Already printed and recorded by the debug callback.
                async move |_: UntypedMessage, _cx| Ok(()),
                agent_client_protocol::on_receive_notification!(),
            )
            .connect_with(agent, async move |cx: ConnectionTo<Agent>| {
                cx.send_request(InitializeRequest::new(ProtocolVersion::V1)).block_task().await?;
                let session = cx.send_request(NewSessionRequest::new(cwd)).block_task().await?;
                let turn = cx
                    .send_request(PromptRequest::new(
                        session.session_id,
                        vec![ContentBlock::Text(TextContent::new("say hi"))],
                    ))
                    .block_task()
                    .await?;
                println!("stop reason: {:?}", turn.stop_reason);
                cx.send_request(UntypedMessage::new("quota/status", json!({}))?).block_task().await
            }),
    )?;

    let quota = serde_json::to_string_pretty(&quota)?;
    println!("quota/status: {quota}");
    fs::write(out.join("quota_status.json"), quota + "\n")?;
    Ok(())
}
