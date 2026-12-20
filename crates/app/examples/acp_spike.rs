//! Records what the Claude Code ACP adapter sends during a few short turns.
//!
//! Usage: `acp_spike <session-cwd> <output-dir> [prompt]...`
//!
//! The session asks before each change, and the spike allows every request once.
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
    AcpAgent, Agent, Client, LineDirection, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            ContentBlock, InitializeRequest, NewSessionRequest, PermissionOptionKind,
            PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
            RequestPermissionResponse, SelectedPermissionOutcome, SetSessionModeRequest,
            TextContent,
        },
    },
};
use claude_ui::adapters::acp::{adapter_command, client_capabilities};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let (Some(cwd), Some(out)) = (args.next(), args.next()) else {
        return Err("usage: acp_spike <session-cwd> <output-dir>".into());
    };
    let mut prompts: Vec<_> = args
        .map(|text| text.to_string_lossy().into_owned())
        .collect();
    if prompts.is_empty() {
        prompts.push("say hi".into());
    }
    let cwd = std::path::absolute(cwd)?;
    fs::create_dir_all(&cwd)?;
    fs::create_dir_all(&out)?;

    let configured = env::var_os("CLAUDE_UI_ACP_ADAPTER").map(PathBuf::from);
    let config = adapter_command(configured.as_deref(), env::var_os("PATH").as_deref());
    println!(
        "adapter: {} {:?}",
        config.command().display(),
        config.arguments()
    );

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
            writeln!(file, "{}", json!({ "from": from, "message": message }))
                .expect("write transcript");
        }
    });

    let quota = futures::executor::block_on(
        Client
            .v1()
            .name("claude-ui-spike")
            .on_receive_request(
                async move |request: RequestPermissionRequest, responder, _cx| {
                    let allow = request
                        .options
                        .iter()
                        .find(|option| option.kind == PermissionOptionKind::AllowOnce);
                    let outcome = match allow {
                        Some(option) => RequestPermissionOutcome::Selected(
                            SelectedPermissionOutcome::new(option.option_id.clone()),
                        ),
                        None => RequestPermissionOutcome::Cancelled,
                    };
                    responder.respond(RequestPermissionResponse::new(outcome))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_notification(
                // Already printed and recorded by the debug callback.
                async move |_: UntypedMessage, _cx| Ok(()),
                agent_client_protocol::on_receive_notification!(),
            )
            .connect_with(agent, async move |cx: ConnectionTo<Agent>| {
                cx.send_request(
                    InitializeRequest::new(ProtocolVersion::V1)
                        .client_capabilities(client_capabilities()),
                )
                .block_task()
                .await?;
                let session = cx
                    .send_request(NewSessionRequest::new(cwd))
                    .block_task()
                    .await?;
                cx.send_request(SetSessionModeRequest::new(
                    session.session_id.clone(),
                    "default",
                ))
                .block_task()
                .await?;
                for prompt in prompts {
                    let turn = cx
                        .send_request(PromptRequest::new(
                            session.session_id.clone(),
                            vec![ContentBlock::Text(TextContent::new(prompt))],
                        ))
                        .block_task()
                        .await?;
                    println!("stop reason: {:?}", turn.stop_reason);
                }
                cx.send_request(UntypedMessage::new("quota/status", json!({}))?)
                    .block_task()
                    .await
            }),
    )?;

    let quota = serde_json::to_string_pretty(&quota)?;
    println!("quota/status: {quota}");
    fs::write(out.join("quota_status.json"), quota + "\n")?;
    Ok(())
}
