//! 审计内置合成邮件的存档价值评分，只输出编号、分数和聚合统计。

use mailbox_core::{AppConfig, AppPaths, LlmClientConfig, SecretStore};
use mailbox_storage::AppSecretStore;
use serde::{Deserialize, Serialize};
use std::time::Instant;

use super::{
    DeidSession, DeidSubject, append_deid_hint, build_message_summary_request_prepared,
    deid_gate_error, deid_session_lazy, deid_token_read, ensure_ai_privacy_enabled, llm_send,
    offline_expected_policy, prepare_ai_text,
};

const CASE_SET: &str = "synthetic-importance-v1";

#[derive(Deserialize)]
struct Case {
    id: String,
    expected: u8,
    subject: String,
    body: String,
}

#[derive(Serialize)]
struct Score {
    id: String,
    expected: u8,
    actual: Option<u8>,
    status: &'static str,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    cases: usize,
    scored: usize,
    exact: usize,
    within_one: usize,
    absolute_error_sum: usize,
    unknown: usize,
    false_cleanup_through_two: usize,
    false_cleanup_at_configured_threshold: usize,
}

fn summarize(scores: &[Score], configured_threshold: u8) -> Totals {
    let mut totals = Totals {
        cases: scores.len(),
        ..Totals::default()
    };
    for score in scores {
        let Some(actual) = score.actual else {
            totals.unknown += 1;
            continue;
        };
        let error = score.expected.abs_diff(actual);
        totals.scored += 1;
        totals.absolute_error_sum += usize::from(error);
        totals.exact += usize::from(error == 0);
        totals.within_one += usize::from(error <= 1);
        if score.expected >= 3 {
            totals.false_cleanup_through_two += usize::from(actual <= 2);
            totals.false_cleanup_at_configured_threshold +=
                usize::from(actual <= configured_threshold);
        }
    }
    totals
}

fn cases() -> Result<Vec<Case>, serde_json::Error> {
    serde_json::from_str(include_str!("importance_cases.json"))
}

fn isolated_deid(config: &AppConfig, directory: &tempfile::TempDir) -> Result<DeidSession, String> {
    if !config.deid.enabled {
        return Ok(DeidSession::passthrough());
    }
    let paths = AppPaths::from_config_dir(directory.path());
    let db = mailbox_storage::DbService::open_app(&paths).map_err(|error| error.to_string())?;
    let token = deid_token_read(&AppSecretStore).map_err(|error| deid_gate_error(&error))?;
    deid_session_lazy(config, db, token, offline_expected_policy(&config.deid))
        .map_err(|error| deid_gate_error(&error))
}

async fn run(config: &AppConfig) -> Result<serde_json::Value, String> {
    ensure_ai_privacy_enabled(config).map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut deid = isolated_deid(config, &directory)?;
    let runtime = LlmClientConfig::from_app_config(config);
    let api_key = AppSecretStore
        .get_secret(&crate::llm_api_key_target())
        .map_err(|error| error.to_string())?;
    let tool = mailbox_core::message_summary_submit_tool();
    let mut scores = Vec::new();
    let started = Instant::now();
    let mut gated = false;
    for case in cases().map_err(|error| error.to_string())? {
        let mut score = Score {
            id: case.id,
            expected: case.expected,
            actual: None,
            status: "not_run",
        };
        if !gated {
            let input = format!(
                "主题：{}\n发件人：audit@example.test\n\n正文：\n{}",
                case.subject, case.body
            );
            match prepare_ai_text(&mut deid, DeidSubject::Adhoc, &input).await {
                Ok(redacted) if crate::require_app_unlocked().is_ok() => {
                    let mut request =
                        build_message_summary_request_prepared(&redacted, &runtime.model, config);
                    append_deid_hint(&mut request, &deid);
                    match llm_send(&deid, &runtime, api_key.as_deref(), &request, &tool).await {
                        Ok(json) => {
                            score.actual = mailbox_core::parse_message_summary_json(&json).1;
                            score.status = if score.actual.is_some() {
                                "scored"
                            } else {
                                "missing_grade"
                            };
                        }
                        Err(_) => score.status = "request_failed",
                    }
                }
                _ => {
                    gated = true;
                    score.status = "privacy_gate";
                }
            }
        }
        scores.push(score);
    }
    let threshold = config.ai_triage.cleanup_threshold.min(5);
    let totals = summarize(&scores, threshold);
    Ok(serde_json::json!({
        "caseSet": CASE_SET,
        "model": runtime.model,
        "configuredThreshold": threshold,
        "elapsedMs": started.elapsed().as_millis(),
        "totals": totals,
        "scores": scores,
        "complete": totals.unknown == 0,
    }))
}

pub(crate) fn run_cli() -> Result<bool, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let report = runtime.block_on(run(&config))?;
    if let Some(receipt) = std::env::args_os().find_map(|arg| {
        arg.to_str()
            .and_then(|value| value.strip_prefix("--diagnostic-receipt="))
            .map(std::path::PathBuf::from)
    }) {
        std::fs::write(
            receipt,
            serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
    } else {
        println!("{report}");
    }
    Ok(report["complete"] == true)
}

#[test]
fn importance_fixture_is_balanced_and_totals_keep_missing_scores_distinct() {
    use std::collections::HashSet;
    let cases = cases().unwrap();
    let mut grades = [0usize; 6];
    let mut ids = HashSet::new();
    for case in &cases {
        assert!(ids.insert(case.id.as_str()));
        assert!(!case.subject.trim().is_empty() && !case.body.trim().is_empty());
        grades[usize::from(case.expected)] += 1;
    }
    assert_eq!(grades, [4; 6]);
    let scores = [
        Score {
            id: "safe".into(),
            expected: 1,
            actual: Some(1),
            status: "scored",
        },
        Score {
            id: "bad".into(),
            expected: 5,
            actual: Some(2),
            status: "scored",
        },
        Score {
            id: "missing".into(),
            expected: 3,
            actual: None,
            status: "missing_grade",
        },
    ];
    let totals = summarize(&scores, 1);
    assert_eq!((totals.cases, totals.scored, totals.unknown), (3, 2, 1));
    assert_eq!(
        (totals.exact, totals.within_one, totals.absolute_error_sum),
        (1, 1, 3)
    );
    assert_eq!(totals.false_cleanup_through_two, 1);
    assert_eq!(totals.false_cleanup_at_configured_threshold, 0);
}
