//! LLM OpenAI-compatible client tests.

use mailbox_core::{
    AppConfig, LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmRole,
    build_llm_chat_completion_payload, parse_llm_chat_completion_response,
};

#[test]
fn llm_client_uses_configured_openai_compatible_endpoint() {
    let mut app_config = AppConfig::default();
    app_config.llm.base_url = Some("https://llm.example.com/v1/".to_owned());
    app_config.llm.model = Some("mailbox-test".to_owned());

    let config = LlmClientConfig::from_app_config(&app_config);

    assert_eq!(
        config.chat_completions_url().as_str(),
        "https://llm.example.com/v1/chat/completions"
    );
    assert_eq!(config.model, "mailbox-test");
    assert!(config.requires_api_key);
}

#[test]
fn llm_client_falls_back_to_local_ollama_openai_compatible_endpoint() {
    let config = LlmClientConfig::from_app_config(&AppConfig::default());

    assert_eq!(
        config.chat_completions_url().as_str(),
        "http://127.0.0.1:11434/v1/chat/completions"
    );
    assert_eq!(config.model, "llama3.2");
    assert!(!config.requires_api_key);
}

#[test]
fn llm_payload_keeps_messages_and_generation_limits() {
    let request = LlmChatRequest::chat(
        "mailbox-test",
        vec![
            LlmChatMessage::new(LlmRole::System, "只输出摘要"),
            LlmChatMessage::new(LlmRole::User, "邮件正文"),
        ],
        256,
        "0.2",
    );

    let payload = build_llm_chat_completion_payload(&request).expect("payload builds");

    assert_eq!(payload["model"], "mailbox-test");
    assert_eq!(payload["max_tokens"], 256);
    assert!((payload["temperature"].as_f64().unwrap_or(0.0) - 0.2).abs() < 1e-6);
    assert_eq!(payload["messages"][0]["role"], "system");
    assert_eq!(payload["messages"][1]["content"], "邮件正文");
}

#[test]
fn llm_response_parser_extracts_first_message_content() {
    let body = r#"{
      "choices": [
        {"message": {"role": "assistant", "content": "摘要完成"}}
      ]
    }"#;

    let content = parse_llm_chat_completion_response(body).expect("response parses");

    assert_eq!(content, "摘要完成");
}

#[test]
fn llm_tool_call_arguments_parser() {
    use mailbox_core::parse_llm_tool_call_arguments;
    let body = r#"{
      "choices": [{
        "message": {
          "role": "assistant",
          "content": null,
          "tool_calls": [{
            "id": "c1",
            "type": "function",
            "function": {
              "name": "submit_inbox_summary",
              "arguments": "{\"overview\":\"ok\",\"items\":[]}"
            }
          }]
        }
      }]
    }"#;
    let args = parse_llm_tool_call_arguments(body, "submit_inbox_summary").expect("args");
    assert!(args.contains("overview"));
}

#[test]
fn llm_extract_json_from_fenced_markdown() {
    use mailbox_core::extract_json_object_from_text;
    let text = "说明\n```json\n{\"overview\":\"a\",\"items\":[]}\n```\n";
    let json = extract_json_object_from_text(text).expect("json");
    assert!(json.contains("overview"));
}

#[test]
fn format_message_summary_from_structured_json() {
    use mailbox_core::format_message_summary_from_json;
    let text = format_message_summary_from_json(r#"{"bullets":["一点","二点"]}"#);
    assert!(text.contains("- 一点"));
    assert!(text.contains("- 二点"));
}

#[test]
fn parse_message_summary_json_extracts_importance() {
    use mailbox_core::parse_message_summary_json;
    // 正常值
    let (text, importance) = parse_message_summary_json(r#"{"bullets":["一点"],"importance":4}"#);
    assert!(text.contains("- 一点"));
    assert_eq!(importance, Some(4));
    // 缺失 → None（上层落库按 2）
    let (_, importance) = parse_message_summary_json(r#"{"bullets":["一点"]}"#);
    assert_eq!(importance, None);
    // 越界 / 浮点 / 字符串一律容忍为 None，不做钳制
    for json in [
        r#"{"bullets":["x"],"importance":7}"#,
        r#"{"bullets":["x"],"importance":-1}"#,
        r#"{"bullets":["x"],"importance":3.5}"#,
        r#"{"bullets":["x"],"importance":"5"}"#,
    ] {
        let (_, importance) = parse_message_summary_json(json);
        assert_eq!(importance, None, "json={json}");
    }
}

#[test]
fn format_draft_reply_from_structured_json() {
    use mailbox_core::format_draft_reply_from_json;
    assert_eq!(
        format_draft_reply_from_json(r#"{"body":"你好\n\n谢谢"}"#),
        "你好\n\n谢谢"
    );
}

// 在 HTTP 边界给出模型响应，保留真实客户端与三阶段降级逻辑。
#[allow(
    clippy::disallowed_methods,
    reason = "core 测试直接验证 send_llm_structured_json 协议行为；app 层统一走 deid::llm_send"
)]
async fn summary_with_replies(
    replies: Vec<serde_json::Value>,
) -> (
    Result<String, mailbox_core::AppError>,
    Vec<serde_json::Value>,
) {
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&requests);
    let server = tokio::spawn(async move {
        for reply in replies {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut content_length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = value.trim().parse::<usize>().unwrap();
                }
            }
            let mut body = vec![0; content_length];
            reader.read_exact(&mut body).await.unwrap();
            captured
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
            let body = reply.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    });
    let mut config = LlmClientConfig::from_app_config(&AppConfig::default());
    config.base_url = format!("http://{address}/v1").parse().unwrap();
    config.timeout = std::time::Duration::from_secs(2);
    let request = LlmChatRequest::chat(
        "test",
        vec![LlmChatMessage::new(LlmRole::System, "输出 JSON 摘要")],
        256,
        "0.2",
    );
    let result = mailbox_core::send_llm_structured_json(
        &config,
        None,
        &request,
        &mailbox_core::message_summary_submit_tool(),
    )
    .await;
    server.abort();
    let captured = requests.lock().unwrap().clone();
    (result, captured)
}

#[tokio::test]
async fn message_summary_retries_empty_and_wrong_shape_instead_of_returning_raw_json() {
    use serde_json::json;
    let (result, requests) = summary_with_replies(vec![
        json!({"choices":[{"message":{"tool_calls":[{"function":{"name":"submit_message_summary","arguments":"{}"}}]}}]}),
        json!({"choices":[{"message":{"content":"{\"bullets\":[{\"text\":\"错误形态\"}]}"}}]}),
        json!({"choices":[{"message":{"content":"{\"bullets\":[\"有效摘要\"]}"}}]})
    ]).await;
    assert_eq!(result.unwrap(), r#"{"bullets":["有效摘要"]}"#);
    assert_eq!(requests.len(), 3);
    assert!(
        requests[1]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("bullets")
    );
}

#[tokio::test]
async fn message_summary_rejects_all_empty_responses() {
    let reply = serde_json::json!({"choices":[{"message":{"content":"{}"}}]});
    let (result, requests) = summary_with_replies(vec![reply; 3]).await;
    assert!(result.is_err(), "空对象不能被当成成功总结");
    assert_eq!(requests.len(), 3);
}
