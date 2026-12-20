//! Translates the adapter's messages to domain types.
//!
//! All knowledge of Claude-specific extensions is here: `quota/*`, and the
//! `_meta.claudeCode` fields that link subagents to their tool calls.

use agent_client_protocol::{
    Error,
    v1::schema::{
        ConfigOptionUpdate, ContentBlock, ContentChunk, Meta, PermissionOptionKind,
        PlanEntryStatus, PromptResponse, RequestPermissionRequest, SessionConfigKind,
        SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOptions, SessionInfo,
        SessionNotification, SessionUpdate, StopReason, ToolCallContent, ToolCallStatus,
        ToolCallUpdate, ToolKind as AcpToolKind,
    },
};
use chrono::{DateTime, Utc};
use domain::{
    chat::{
        Message, PermissionOption, PlanStatus, PlanStep, ToolContent, ToolKind, ToolStatus,
        ToolUpdate, TurnEnd, Update,
    },
    options::{Choice, OptionKind, SessionOption},
    usage::{UsageLevel, UsageWindow},
};
use serde::Deserialize;
use serde_json::Value;

use super::{Event, PastSession};

/// The agent type that Claude Code uses when a launch names none.
const DEFAULT_SUBAGENT: &str = "general-purpose";

/// Translates a notification. `None` is one the app does not use.
pub fn notification(method: &str, params: &Value) -> Option<Event> {
    match method {
        "session/update" => match SessionNotification::deserialize(params) {
            Ok(notification) => match notification.update {
                SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate {
                    config_options, ..
                }) => Some(Event::Options(session_options(config_options))),
                SessionUpdate::CurrentModeUpdate(update) => {
                    Some(Event::Mode(update.current_mode_id.to_string()))
                }
                SessionUpdate::SessionInfoUpdate(update) => update.title.take().map(Event::Title),
                update => session_update(update).map(Event::Chat),
            },
            Err(error) => {
                eprintln!("ignored a session update: {error}");
                None
            }
        },
        "quota/status_update" => usage_windows(params).map(Event::Usage),
        _ => None,
    }
}

fn session_update(update: SessionUpdate) -> Option<Update> {
    match update {
        SessionUpdate::UserMessageChunk(chunk) => message(chunk).map(Update::UserChunk),
        SessionUpdate::AgentMessageChunk(chunk) => message(chunk).map(Update::AgentChunk),
        SessionUpdate::AgentThoughtChunk(chunk) => message(chunk).map(Update::ThoughtChunk),
        SessionUpdate::ToolCall(call) => {
            let subagent = matches!(claude_code(&call.meta, "toolName"), Some("Agent" | "Task"))
                .then(|| DEFAULT_SUBAGENT.to_owned());
            let update = tool_update(call.into());
            Some(Update::Tool(ToolUpdate {
                subagent: update.subagent.or(subagent),
                ..update
            }))
        }
        SessionUpdate::ToolCallUpdate(update) => Some(Update::Tool(tool_update(update))),
        SessionUpdate::Plan(plan) => Some(Update::Plan(
            plan.entries
                .into_iter()
                .map(|entry| PlanStep {
                    text: entry.content,
                    status: match entry.status {
                        PlanEntryStatus::InProgress => PlanStatus::Running,
                        PlanEntryStatus::Completed => PlanStatus::Done,
                        _ => PlanStatus::Pending,
                    },
                })
                .collect(),
        )),
        _ => None,
    }
}

pub fn past_sessions(sessions: Vec<SessionInfo>) -> Vec<PastSession> {
    let translate = |session: SessionInfo| PastSession {
        id: session.session_id.to_string(),
        title: session.title.filter(|title| !title.trim().is_empty()),
        updated_at: session.updated_at.and_then(|time| time.parse().ok()),
    };
    sessions.into_iter().map(translate).collect()
}

/// The model and mode options, which are the ones the app shows.
pub fn session_options(options: Vec<SessionConfigOption>) -> Vec<SessionOption> {
    let translate = |option: SessionConfigOption| {
        let kind = match option.category? {
            SessionConfigOptionCategory::Model => OptionKind::Model,
            SessionConfigOptionCategory::Mode => OptionKind::Mode,
            _ => return None,
        };
        let SessionConfigKind::Select(select) = option.kind else {
            return None;
        };
        let choices = match select.options {
            SessionConfigSelectOptions::Ungrouped(choices) => choices,
            SessionConfigSelectOptions::Grouped(groups) => {
                groups.into_iter().flat_map(|group| group.options).collect()
            }
            _ => return None,
        };
        Some(SessionOption {
            id: option.id.to_string(),
            name: option.name,
            kind,
            current: select.current_value.to_string(),
            choices: choices
                .into_iter()
                .map(|choice| Choice {
                    id: choice.value.to_string(),
                    name: choice.name,
                    description: choice.description,
                })
                .collect(),
        })
    };
    options.into_iter().filter_map(translate).collect()
}

/// `None` for what a subagent says: its final report is the result of its tool call.
fn message(chunk: ContentChunk) -> Option<Message> {
    if claude_code(&chunk.meta, "parentToolUseId").is_some() {
        return None;
    }
    Some(Message {
        id: chunk.message_id.map(|id| id.to_string()),
        text: text(&chunk.content),
    })
}

fn tool_update(update: ToolCallUpdate) -> ToolUpdate {
    let fields = update.fields;
    let subagent = fields
        .raw_input
        .as_ref()
        .and_then(|input| input["subagent_type"].as_str());
    ToolUpdate {
        id: update.tool_call_id.to_string(),
        title: fields.title,
        kind: fields.kind.map(|kind| match kind {
            AcpToolKind::Read => ToolKind::Read,
            AcpToolKind::Edit => ToolKind::Edit,
            AcpToolKind::Delete => ToolKind::Delete,
            AcpToolKind::Move => ToolKind::Move,
            AcpToolKind::Search => ToolKind::Search,
            AcpToolKind::Execute => ToolKind::Execute,
            AcpToolKind::Think => ToolKind::Think,
            AcpToolKind::Fetch => ToolKind::Fetch,
            _ => ToolKind::Other,
        }),
        status: fields.status.map(|status| match status {
            ToolCallStatus::InProgress => ToolStatus::Running,
            ToolCallStatus::Completed => ToolStatus::Done,
            ToolCallStatus::Failed => ToolStatus::Failed,
            _ => ToolStatus::Pending,
        }),
        content: fields.content.map(|content| {
            content
                .into_iter()
                .filter_map(|content| match content {
                    ToolCallContent::Content(content) => {
                        Some(ToolContent::Text(text(&content.content)))
                    }
                    ToolCallContent::Diff(diff) => Some(ToolContent::Diff {
                        path: diff.path,
                        old: diff.old_text,
                        new: diff.new_text,
                    }),
                    _ => None,
                })
                .collect()
        }),
        locations: fields.locations.map(|locations| {
            locations
                .into_iter()
                .map(|location| location.path)
                .collect()
        }),
        subagent: subagent.map(Into::into),
        parent: claude_code(&update.meta, "parentToolUseId").map(Into::into),
    }
}

fn text(content: &ContentBlock) -> String {
    match content {
        ContentBlock::Text(text) => text.text.clone(),
        ContentBlock::ResourceLink(link) => format!("[{}]({})", link.name, link.uri),
        ContentBlock::Image(_) => "[image]".into(),
        ContentBlock::Audio(_) => "[audio]".into(),
        _ => "[attachment]".into(),
    }
}

fn claude_code<'a>(meta: &'a Option<Meta>, field: &str) -> Option<&'a str> {
    meta.as_ref()?.get("claudeCode")?.get(field)?.as_str()
}

/// `id` is what the app will answer the request with.
pub fn permission_request(id: String, request: RequestPermissionRequest) -> Update {
    Update::PermissionRequested {
        id,
        tool: tool_update(request.tool_call),
        options: request
            .options
            .into_iter()
            .map(|option| PermissionOption {
                id: option.option_id.to_string(),
                name: option.name,
                allows: matches!(
                    option.kind,
                    PermissionOptionKind::AllowOnce | PermissionOptionKind::AllowAlways
                ),
            })
            .collect(),
    }
}

pub fn turn_end(result: &Result<PromptResponse, Error>) -> TurnEnd {
    match result.as_ref().map(|response| response.stop_reason) {
        Ok(StopReason::EndTurn) => TurnEnd::Done,
        Ok(StopReason::Cancelled) => TurnEnd::Cancelled,
        Ok(StopReason::MaxTokens) => TurnEnd::Failed("The reply reached the token limit.".into()),
        Ok(StopReason::MaxTurnRequests) => {
            TurnEnd::Failed("The turn reached its request limit.".into())
        }
        Ok(StopReason::Refusal) => TurnEnd::Failed("Claude declined to continue.".into()),
        Ok(other) => TurnEnd::Failed(format!("The turn stopped: {other:?}")),
        Err(error) => TurnEnd::Failed(error.to_string()),
    }
}

/// Reads a `quota/status` result or a `quota/status_update`. `None` if it has another shape.
pub fn usage_windows(quota: &Value) -> Option<Vec<UsageWindow>> {
    #[derive(Deserialize)]
    struct Quota {
        pools: Vec<Pool>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Pool {
        pool_id: String,
        label: String,
        meters: Vec<Meter>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meter {
        meter_id: String,
        label: String,
        used_percent: Option<f64>,
        resets_at: Option<DateTime<Utc>>,
        status: Option<String>,
    }

    let quota = Quota::deserialize(quota)
        .inspect_err(|error| eprintln!("ignored a quota status: {error}"))
        .ok()?;
    let window = |id, label, meter: Meter| UsageWindow {
        id,
        label,
        used_percent: meter.used_percent,
        resets_at: meter.resets_at,
        level: match meter.status.as_deref() {
            Some("exceeded") => UsageLevel::Exhausted,
            Some("warning") => UsageLevel::Warning,
            _ => UsageLevel::Normal,
        },
    };
    let windows = quota
        .pools
        .into_iter()
        .filter(|pool| pool.pool_id != "extra_usage")
        .flat_map(|pool| {
            // The plan has several windows. Any other pool is the one window of a model.
            let plan = pool.pool_id == "plan";
            pool.meters.into_iter().map(move |meter| {
                if plan {
                    window(meter.meter_id.clone(), meter.label.clone(), meter)
                } else {
                    window(pool.pool_id.clone(), pool.label.clone(), meter)
                }
            })
        });
    Some(windows.collect())
}

#[cfg(test)]
mod tests {
    use domain::chat::{Answer, Chat, Entry, SessionState};
    use serde_json::json;

    use super::*;

    /// Runs a transcript recorded by the `acp_spike` example through the translation.
    fn replay(transcript: &str) -> (Chat, Vec<Vec<UsageWindow>>) {
        let mut chat = Chat::default();
        let mut usage = Vec::new();
        for line in transcript.lines() {
            let line: Value = serde_json::from_str(line).unwrap();
            let message = &line["message"];
            let params = &message["params"];
            let result = &message["result"];
            match message["method"].as_str() {
                Some("session/prompt") => {
                    let text = params["prompt"][0]["text"].as_str().unwrap();
                    chat.apply(Update::PromptSent(text.into()));
                }
                Some("session/request_permission") => {
                    let request = RequestPermissionRequest::deserialize(params).unwrap();
                    chat.apply(permission_request(message["id"].to_string(), request));
                    assert_eq!(chat.state(), SessionState::NeedsYou);
                }
                Some(method) if line["from"] == "agent" => match notification(method, params) {
                    Some(Event::Chat(update)) => {
                        chat.apply(update);
                    }
                    Some(Event::Usage(windows)) => usage.push(windows),
                    Some(Event::Mode(_) | Event::Options(_) | Event::Title(_)) | None => {}
                    Some(event) => panic!("{event:?}"),
                },
                Some(_) => {}
                None => {
                    if let Some(option) = result["outcome"]["optionId"].as_str() {
                        let id = message["id"].to_string();
                        chat.apply(Update::PermissionAnswered {
                            id,
                            option: option.into(),
                        });
                    } else if result["stopReason"].is_string() {
                        let response = PromptResponse::deserialize(result).unwrap();
                        chat.apply(Update::TurnEnded(turn_end(&Ok(response))));
                    }
                }
            }
        }
        (chat, usage)
    }

    #[test]
    fn translates_a_turn_with_an_edit_a_permission_and_a_subagent() {
        let (chat, _) = replay(include_str!(
            "../../../tests/fixtures/acp/edit_permission_subagent.jsonl"
        ));
        assert_eq!(chat.state(), SessionState::Done);

        let tools: Vec<_> = chat
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Tool(tool) => Some(tool),
                _ => None,
            })
            .collect();
        let summary: Vec<_> = tools
            .iter()
            .map(|tool| (tool.title.as_str(), tool.kind, tool.status))
            .collect();
        assert_eq!(
            summary,
            [
                ("Read note.txt", ToolKind::Read, ToolStatus::Done),
                ("Edit note.txt", ToolKind::Edit, ToolStatus::Done),
                ("touch made.txt", ToolKind::Execute, ToolStatus::Done),
                ("Read note.txt content", ToolKind::Think, ToolStatus::Done),
                ("Read note.txt", ToolKind::Read, ToolStatus::Done),
            ]
        );
        assert_eq!(
            tools[1].content,
            [ToolContent::Diff {
                path: "/work/demo/note.txt".into(),
                old: Some("one".into()),
                new: "two".into(),
            }]
        );

        let [.., launch, child] = tools[..] else {
            panic!("{tools:?}")
        };
        assert_eq!(launch.subagent.as_deref(), Some("general-purpose"));
        assert_eq!(launch.parent, None);
        assert_eq!(child.parent.as_ref(), Some(&launch.id));
        assert_eq!(child.subagent, None);

        let answers: Vec<_> = chat
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Permission(permission) => Some((&permission.tool_id, &permission.answer)),
                _ => None,
            })
            .collect();
        let allowed = &Answer::Chosen("allow-once".into());
        assert_eq!(answers, [(&tools[1].id, allowed), (&tools[2].id, allowed)]);
    }

    #[test]
    fn translates_pushed_and_requested_usage() {
        let (_, pushed) = replay(include_str!("../../../tests/fixtures/acp/say_hi.jsonl"));
        // Without a usage read, the first push has no percentage.
        assert_eq!(pushed[0].len(), 1);
        assert_eq!(pushed[0][0].used_percent, None);

        let status = include_str!("../../../tests/fixtures/acp/quota_status.json");
        let windows = usage_windows(&serde_json::from_str(status).unwrap()).unwrap();
        assert_eq!(pushed[1], windows);
        let summary: Vec<_> = windows
            .iter()
            .map(|w| (w.id.as_str(), w.used_percent, w.level))
            .collect();
        assert_eq!(
            summary,
            [
                ("five_hour", Some(6.3), UsageLevel::Normal),
                ("seven_day", Some(9.7), UsageLevel::Normal),
            ]
        );
        assert_eq!(
            windows[0].resets_at,
            Some("2026-12-19T10:10:00Z".parse().unwrap())
        );
    }

    #[test]
    fn reads_usage_levels_and_model_windows() {
        let meter = |status| json!({ "meterId": "seven_day", "label": "Weekly", "status": status });
        let quota = json!({ "pools": [
            { "poolId": "plan", "label": "Plan", "meters": [meter("warning")] },
            { "poolId": "seven_day_opus", "label": "Opus weekly", "meters": [meter("exceeded")] },
            { "poolId": "extra_usage", "label": "Extra usage", "meters": [meter("ok")] },
        ]});
        let windows = usage_windows(&quota).unwrap();
        let summary: Vec<_> = windows
            .iter()
            .map(|w| (&*w.id, &*w.label, w.level))
            .collect();
        assert_eq!(
            summary,
            [
                ("seven_day", "Weekly", UsageLevel::Warning),
                ("seven_day_opus", "Opus weekly", UsageLevel::Exhausted),
            ]
        );
        assert_eq!(usage_windows(&json!({ "pools": [] })), Some(vec![]));
        assert_eq!(usage_windows(&json!({ "limits": 1 })), None);
    }

    #[test]
    fn reads_the_model_and_mode_options() {
        let option = |category: &str, options: Value| {
            json!({ "id": category, "name": category, "category": category, "type": "select",
                "currentValue": "b", "options": options })
        };
        let choices = json!([{ "value": "a", "name": "A" }, { "value": "b", "name": "B" }]);
        let update = json!({ "sessionId": "s", "update": {
            "sessionUpdate": "config_option_update",
            "configOptions": [
                option("model", json!([{ "group": "g", "name": "G", "options": choices }])),
                option("speed", choices.clone()),
                option("mode", choices),
            ],
        }});
        let Some(Event::Options(options)) = notification("session/update", &update) else {
            panic!("no options");
        };
        let summary: Vec<_> = options
            .iter()
            .map(|o| (o.kind, o.current_name(), o.choices.len()))
            .collect();
        assert_eq!(
            summary,
            [(OptionKind::Model, "B", 2), (OptionKind::Mode, "B", 2)]
        );
    }

    #[test]
    fn ignores_what_it_does_not_know() {
        let update = json!({ "sessionId": "s", "update": { "sessionUpdate": "from_the_future" } });
        assert!(notification("session/update", &update).is_none());
        assert!(notification("_vendor/thing", &json!({})).is_none());
    }

    #[test]
    fn a_subagents_own_text_stays_out_of_the_chat() {
        let update = json!({ "sessionId": "s", "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": "inner" },
            "_meta": { "claudeCode": { "parentToolUseId": "t" } },
        }});
        assert!(notification("session/update", &update).is_none());
    }
}
