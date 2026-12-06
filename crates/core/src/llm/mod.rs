#![allow(clippy::wildcard_imports)]
//! 领域子模块（自动拆分，保持单文件 <400 行）。

#[allow(unused_imports)]
pub(crate) use super::*;
pub(crate) use crate::{AppConfig, AppError, AppResult};
pub(crate) use reqwest::{Client, StatusCode, Url};
pub(crate) use serde::{Deserialize, Serialize};
pub(crate) use serde_json::{Value, json};
pub(crate) use std::time::Duration;

mod json;
pub use json::extract_json_object_from_text;
#[allow(unused_imports)]
pub(crate) use json::*;
mod tools;
#[allow(unused_imports)]
pub(crate) use tools::*;
pub use tools::{
    draft_reply_submit_tool, draft_reply_tool_parameters_schema, format_draft_reply_from_json,
    format_message_summary_from_json, format_thread_summary_from_json, inbox_summary_submit_tool,
    inbox_summary_tool_parameters_schema, message_summary_submit_tool,
    message_summary_tool_parameters_schema, parse_message_summary_json, thread_summary_submit_tool,
    thread_summary_tool_parameters_schema, unsubscribe_submit_tool,
    unsubscribe_tool_parameters_schema,
};
mod types;
#[allow(unused_imports)]
pub(crate) use types::*;
pub use types::{
    LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmFunctionDefinition, LlmRole,
    LlmToolDefinition,
};
mod jev;
#[allow(unused_imports)]
pub(crate) use jev::*;
pub use jev::{
    JevClientConfig, JevProtocol, build_jev_emulation_prompt, build_jev_emulation_request,
    build_jev_evaluation_model_payload, build_jev_systemone_payload, criteria_levels,
    extract_jev_answers,
};
mod jev_score;
#[allow(unused_imports)]
pub(crate) use jev_score::*;
pub use jev_score::{JevScore, level_from_position, parse_jev_score};
mod jev_send;
pub use jev_send::send_jev_questions;
#[allow(unused_imports)]
pub(crate) use jev_send::*;
mod wire;
#[allow(unused_imports)]
pub(crate) use wire::*;
pub use wire::{
    build_llm_chat_completion_payload, parse_llm_chat_completion_response,
    parse_llm_tool_call_arguments, response_format_json_object, send_llm_chat_completion,
    send_llm_chat_completion_guarded, send_llm_chat_completion_raw, send_llm_structured_json,
    send_llm_structured_json_guarded, tool_choice_function,
};
