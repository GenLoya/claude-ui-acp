//! Translates the adapter's messages to domain types.
//!
//! All knowledge of Claude-specific extensions is here: `quota/*`, and the
//! `_meta.claudeCode` fields that link subagents to their tool calls, and the
//! `_meta.terminal_*` fields with the output of commands.

use std::collections::BTreeMap;

use agent_client_protocol::{
    Error,
    v1::schema::{
        AvailableCommand, AvailableCommandInput, CompactionStatus as AcpCompactionStatus,
        ConfigOptionUpdate, ContentBlock, ContentChunk, CreateElicitationRequest,
        CreateElicitationResponse, ElicitationAcceptAction, ElicitationAction,
        ElicitationContentValue, ElicitationMode, ElicitationPropertySchema, EnumOption,
        ImageContent, InitializeResponse, Meta, MultiSelectItems, NoticeSeverity,
        PermissionOptionKind, PlanEntryStatus, PromptResponse, RequestPermissionRequest,
        SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
        SessionConfigSelectOptions, SessionInfo, SessionNotification, SessionUpdate, StopReason,
        StringFormat, ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind as AcpToolKind,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use domain::{
    chat::{
        CompactionStatus, Message, OutputUpdate, PermissionOption, PlanStatus, PlanStep,
        ToolContent, ToolKind, ToolStatus, ToolUpdate, TurnEnd, Update,
    },
    command::SlashCommand,
    form::{Field, Form, FormAnswer, FormChoice, Format, Kind, Value as FormValue},
    image::Image,
    options::{Choice, OptionKind, SessionOption},
    usage::{ContextUse, UsageLevel, UsageWindow},
};
use serde::Deserialize;
use serde_json::Value;

use super::{AgentNotice, Event, Features, PastSession, Severity};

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
                SessionUpdate::AvailableCommandsUpdate(update) => Some(Event::Commands(
                    update
                        .available_commands
                        .into_iter()
                        .map(slash_command)
                        .collect(),
                )),
                SessionUpdate::UsageUpdate(usage) => Some(Event::Context(ContextUse {
                    used: usage.used,
                    size: usage.size,
                })),
                SessionUpdate::Notice(notice) => Some(Event::AgentNotice(AgentNotice {
                    severity: match notice.severity {
                        NoticeSeverity::Warning => Severity::Warning,
                        NoticeSeverity::Error => Severity::Error,
                        _ => Severity::Info,
                    },
                    title: notice.title,
                    description: notice.description.filter(|text| !text.trim().is_empty()),
                })),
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
        SessionUpdate::CompactionUpdate(update) => Some(Update::Compaction {
            id: update.compaction_id.0.to_string(),
            status: match update.status {
                AcpCompactionStatus::Completed => CompactionStatus::Done,
                AcpCompactionStatus::Failed => CompactionStatus::Failed,
                AcpCompactionStatus::Cancelled => CompactionStatus::Cancelled,
                _ => CompactionStatus::Running,
            },
            summary: update
                .summary
                .take()
                .map(|blocks| blocks.iter().map(text).collect()),
            error: update.error.take(),
        }),
        SessionUpdate::CompactionSummaryChunk(chunk) => Some(Update::CompactionSummary {
            id: chunk.compaction_id.0.to_string(),
            text: text(&chunk.content),
        }),
        _ => None,
    }
}

pub fn features(initialized: &InitializeResponse) -> Features {
    let capabilities = &initialized.agent_capabilities;
    let session = &capabilities.session_capabilities;
    Features {
        images: capabilities.prompt_capabilities.image,
        rename: session.title.is_some(),
        delete: session.delete.is_some(),
        fork: session.fork.is_some() && capabilities.load_session,
        resume: session.resume.is_some(),
    }
}

fn slash_command(command: AvailableCommand) -> SlashCommand {
    SlashCommand {
        // Some agents send the slash, too.
        name: command.name.trim_start_matches('/').to_owned(),
        description: command.description,
        hint: match command.input {
            Some(AvailableCommandInput::Unstructured(input)) => Some(input.hint),
            _ => None,
        },
    }
}

/// The content of a prompt.
pub fn content(message: &Message) -> Vec<ContentBlock> {
    let text = Some(&message.text)
        .filter(|text| !text.is_empty())
        .map(|text| ContentBlock::from(text.clone()));
    let images = message.images.iter().map(|image| {
        let data = STANDARD.encode(&image.data);
        ContentBlock::Image(ImageContent::new(data, image.format.mime_type()))
    });
    text.into_iter().chain(images).collect()
}

/// `id` is what the app will answer the form with. `None` for a request that is no form.
pub fn form(id: String, request: CreateElicitationRequest) -> Option<Form> {
    let ElicitationMode::Form(form) = request.mode else {
        return None;
    };
    let schema = form.requested_schema;
    let required = schema.required.unwrap_or_default();
    let fields = schema.properties.into_iter().map(|(key, property)| {
        let required = required.contains(&key);
        field(key, required, property)
    });
    Some(Form {
        id,
        message: request.message,
        fields: fields.collect(),
        answer: FormAnswer::Waiting,
    })
}

fn field(key: String, required: bool, property: ElicitationPropertySchema) -> Field {
    let choices = |options: Vec<EnumOption>| -> Vec<FormChoice> {
        let choice = |option: EnumOption| FormChoice {
            value: option.value,
            title: option.title,
            description: option.description,
        };
        options.into_iter().map(choice).collect()
    };
    let plain = |values: Vec<String>| -> Vec<FormChoice> {
        let choice = |value: String| FormChoice {
            title: value.clone(),
            value,
            description: None,
        };
        values.into_iter().map(choice).collect()
    };
    let size = |size: u64| usize::try_from(size).unwrap_or(usize::MAX);
    let (title, description, kind) = match property {
        ElicitationPropertySchema::String(text) => {
            let options = text.one_of.map(choices).or(text.enum_values.map(plain));
            let kind = match options {
                Some(choices) => Kind::One {
                    choices,
                    default: text.default,
                },
                None => Kind::Text {
                    default: text.default,
                    min_length: text.min_length.map(|length| size(length.into())),
                    max_length: text.max_length.map(|length| size(length.into())),
                    pattern: text.pattern,
                    format: text.format.and_then(|format| match format {
                        StringFormat::Email => Some(Format::Email),
                        StringFormat::Uri => Some(Format::Uri),
                        StringFormat::Date => Some(Format::Date),
                        StringFormat::DateTime => Some(Format::DateTime),
                        _ => None,
                    }),
                },
            };
            (text.title, text.description, kind)
        }
        ElicitationPropertySchema::Number(number) => {
            let kind = Kind::Number {
                default: number.default,
                min: number.minimum,
                max: number.maximum,
                whole: false,
            };
            (number.title, number.description, kind)
        }
        ElicitationPropertySchema::Integer(number) => {
            let kind = Kind::Number {
                default: number.default.map(|number| number as f64),
                min: number.minimum.map(|number| number as f64),
                max: number.maximum.map(|number| number as f64),
                whole: true,
            };
            (number.title, number.description, kind)
        }
        ElicitationPropertySchema::Boolean(answer) => {
            let kind = Kind::Bool {
                default: answer.default,
            };
            (answer.title, answer.description, kind)
        }
        ElicitationPropertySchema::Array(array) => {
            let options = match array.items {
                MultiSelectItems::String(items) => Some(plain(items.values)),
                MultiSelectItems::Titled(items) => Some(choices(items.options)),
                _ => None,
            };
            let kind = options.map_or(Kind::Unsupported, |choices| Kind::Many {
                choices,
                default: array.default.unwrap_or_default(),
                min: array.min_items.map(size),
                max: array.max_items.map(size),
            });
            (array.title, array.description, kind)
        }
        _ => (None, None, Kind::Unsupported),
    };
    Field {
        key,
        title,
        description,
        required,
        kind,
    }
}

pub fn form_response(answer: &FormAnswer) -> CreateElicitationResponse {
    CreateElicitationResponse::new(match answer {
        FormAnswer::Sent(values) => {
            let value = |value: &FormValue| match value.clone() {
                FormValue::Text(text) => ElicitationContentValue::String(text),
                FormValue::Number(number) => ElicitationContentValue::Number(number),
                FormValue::Whole(number) => ElicitationContentValue::Integer(number),
                FormValue::Bool(answer) => ElicitationContentValue::Boolean(answer),
                FormValue::Many(picks) => ElicitationContentValue::StringArray(picks),
            };
            let content = values.iter().map(|(key, it)| (key.clone(), value(it)));
            ElicitationAction::Accept(
                ElicitationAcceptAction::new().content(content.collect::<BTreeMap<_, _>>()),
            )
        }
        FormAnswer::Skipped => ElicitationAction::Decline,
        FormAnswer::Waiting | FormAnswer::Cancelled => ElicitationAction::Cancel,
    })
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
    let id = chunk.message_id.map(|id| id.to_string());
    let image = match &chunk.content {
        ContentBlock::Image(image) => STANDARD.decode(&image.data).ok(),
        _ => None,
    };
    Some(match image.and_then(|data| Image::new(data).ok()) {
        Some(image) => Message {
            id,
            text: String::new(),
            images: vec![image],
        },
        None => Message {
            id,
            text: text(&chunk.content),
            images: Vec::new(),
        },
    })
}

fn tool_update(update: ToolCallUpdate) -> ToolUpdate {
    let fields = update.fields;
    let (output, exit_code) = command_output(update.meta.as_ref());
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
        output,
        exit_code,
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

/// The adapter's extension for what a command prints, which `initialize` asks for.
fn command_output(meta: Option<&Meta>) -> (Option<OutputUpdate>, Option<i32>) {
    let data = |field: &str| {
        let data = meta?.get(field)?.get("data")?.as_str()?;
        Some(data.to_owned())
    };
    let output = data("terminal_output_delta")
        .map(OutputUpdate::Append)
        .or_else(|| data("terminal_output").map(OutputUpdate::Replace));
    let exit_code = meta
        .and_then(|meta| meta.get("terminal_exit")?.get("exit_code")?.as_i64())
        .and_then(|code| i32::try_from(code).ok());
    (output, exit_code)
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
                    Some(
                        Event::Mode(_)
                        | Event::Options(_)
                        | Event::Title(_)
                        | Event::Commands(_)
                        | Event::Context(_)
                        | Event::AgentNotice(_),
                    )
                    | None => {}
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

    fn update(update: Value) -> Option<Event> {
        let params = json!({ "sessionId": "s", "update": update });
        notification("session/update", &params)
    }

    #[test]
    fn translates_what_surrounds_the_chat() {
        let commands = update(json!({
            "sessionUpdate": "available_commands_update",
            "availableCommands": [
                { "name": "compact", "description": "d", "input": { "hint": "how" } },
                { "name": "/clear", "description": "" },
            ],
        }));
        let Some(Event::Commands(commands)) = commands else {
            panic!("{commands:?}")
        };
        assert_eq!(
            (&*commands[0].name, commands[0].hint.as_deref()),
            ("compact", Some("how"))
        );
        assert_eq!((&*commands[1].name, &commands[1].hint), ("clear", &None));

        let usage = json!({ "sessionUpdate": "usage_update", "used": 5, "size": 10 });
        let context = ContextUse { used: 5, size: 10 };
        assert_eq!(update(usage), Some(Event::Context(context)));

        let notice = update(json!({
            "sessionUpdate": "notice", "severity": "warning", "title": "t", "description": " ",
        }));
        let expected = AgentNotice {
            severity: Severity::Warning,
            title: "t".into(),
            description: None,
        };
        assert_eq!(notice, Some(Event::AgentNotice(expected)));
    }

    #[test]
    fn translates_a_compaction() {
        let failed = update(json!({
            "sessionUpdate": "compaction_update", "compactionId": "c", "status": "failed",
            "error": "no room", "summary": [{ "type": "text", "text": "kept" }],
        }));
        assert_eq!(
            failed,
            Some(Event::Chat(Update::Compaction {
                id: "c".into(),
                status: CompactionStatus::Failed,
                summary: Some("kept".into()),
                error: Some("no room".into()),
            }))
        );
        let chunk = update(json!({
            "sessionUpdate": "compaction_summary_chunk", "compactionId": "c",
            "content": { "type": "text", "text": "more" },
        }));
        let more = Update::CompactionSummary {
            id: "c".into(),
            text: "more".into(),
        };
        assert_eq!(chunk, Some(Event::Chat(more)));
    }

    #[test]
    fn translates_command_output_and_images() {
        let tool = |meta: Value| {
            let event = update(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": "t", "_meta": meta,
            }));
            match event {
                Some(Event::Chat(Update::Tool(tool))) => (tool.output, tool.exit_code),
                other => panic!("{other:?}"),
            }
        };
        let data = json!({ "terminal_id": "t", "data": "x" });
        assert_eq!(
            tool(json!({ "terminal_output_delta": data })),
            (Some(OutputUpdate::Append("x".into())), None)
        );
        assert_eq!(
            tool(json!({ "terminal_output": data, "terminal_exit": { "exit_code": 2 } })),
            (Some(OutputUpdate::Replace("x".into())), Some(2))
        );
        assert_eq!(
            tool(json!({ "terminal_exit": { "exit_code": null } })),
            (None, None)
        );

        let chunk = |data: &str| {
            let content = json!({ "type": "image", "mimeType": "image/gif", "data": data });
            match update(json!({ "sessionUpdate": "user_message_chunk", "content": content })) {
                Some(Event::Chat(Update::UserChunk(message))) => message,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(chunk("R0lGODlh").images.len(), 1);
        assert_eq!(chunk("not base64").text, "[image]");
    }

    #[test]
    fn replays_recorded_commands() {
        let (chat, _) = replay(include_str!(
            "../../../tests/fixtures/acp/command_output.jsonl"
        ));
        let calls: Vec<_> = chat
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Tool(tool) => Some((tool.status, tool.output.clone()?)),
                _ => None,
            })
            .collect();
        let [failed, background, _, long] = &calls[..] else {
            panic!("{calls:?}")
        };
        // Its colors are gone.
        let text = "Exit code 3\nline 1\nline 2\nline 3\nred";
        assert_eq!((failed.0, failed.1.text()), (ToolStatus::Failed, text));
        assert_eq!(failed.1.exit_code, Some(3));
        assert!(
            background
                .1
                .text()
                .starts_with("Command running in background")
        );
        assert_eq!(background.1.exit_code, None);
        // The result has the whole output again, which shows once.
        let lines: Vec<_> = (1..=12).map(|line| format!("line {line}")).collect();
        assert_eq!(long.1.text(), lines.join("\n"));
        assert_eq!(long.1.exit_code, Some(0));
    }

    #[test]
    fn replays_a_recorded_compaction() {
        let (chat, _) = replay(include_str!("../../../tests/fixtures/acp/compaction.jsonl"));
        let compactions: Vec<_> = chat
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Compaction(compaction) => Some(compaction),
                _ => None,
            })
            .collect();
        let [compaction] = compactions[..] else {
            panic!("{compactions:?}")
        };
        assert_eq!(compaction.status, CompactionStatus::Done);
        assert!(compaction.summary.contains("Primary Request"));
    }
}
