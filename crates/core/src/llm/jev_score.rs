//! Jev 判定答案的分数解析：量规位置 → 档位，并保留可审计的概率分布。

use super::*;

/// 单题 `score` 判定结果。
#[derive(Debug, Clone, PartialEq)]
pub struct JevScore {
    /// 量规位置（0 起、可含小数）。优先取「概率 × legend 索引的期望」，
    /// 再依次退化为 `position`、`score`——实测两条原生网关的 `score` 都是量规位置，
    /// 但外部网关归一化层会额外给出 0..1 的 `score`，用期望可规避该语义歧义。
    pub position: f64,
    /// `position` 四舍五入并夹取到 `0..levels` 的档位。
    pub level: u8,
    /// 分布集中度；服务端未给出时为 `None`。
    pub confidence: Option<f64>,
    /// 各档位标签 → 概率；`legend` 存在时已把索引键换成 criteria 标签。
    pub probabilities: Vec<(String, f64)>,
    /// 是否来自未校准的模拟通道（`openai-chat`）。
    pub emulated: bool,
}

/// 取 `probabilities` 中可解析为整数索引的键值对（原生协议以 legend 索引为键）。
fn indexed_probabilities(probabilities: &serde_json::Map<String, Value>) -> Vec<(usize, f64)> {
    probabilities
        .iter()
        .filter_map(|(key, value)| Some((key.trim().parse::<usize>().ok()?, value.as_f64()?)))
        .collect()
}

/// 概率分布的期望量规位置；无可解析索引键或权重不足时返回 `None`。
fn expected_position(probabilities: &serde_json::Map<String, Value>) -> Option<f64> {
    let indexed = indexed_probabilities(probabilities);
    let weight: f64 = indexed.iter().map(|(_, probability)| probability).sum();
    if indexed.is_empty() || weight <= f64::EPSILON {
        return None;
    }
    let weighted: f64 = indexed
        .iter()
        .map(|(index, probability)| u32::try_from(*index).map_or(0.0, f64::from) * probability)
        .sum();
    Some(weighted / weight)
}

/// 量规位置 → 档位：四舍五入后夹取到 `0..=levels-1`；非有限值按 0 处理。
#[must_use]
pub fn level_from_position(position: f64, levels: usize) -> u8 {
    if levels == 0 {
        return 0;
    }
    let max = u32::try_from(levels.saturating_sub(1)).unwrap_or(u32::MAX);
    let rounded = if position.is_nan() {
        0.0
    } else {
        position.round()
    };
    let clamped = rounded.clamp(0.0, f64::from(max));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "已 clamp 到 [0, levels-1]，且 levels 取自 u32 范围内"
    )]
    let level = clamped as u32;
    u8::try_from(level).unwrap_or(0)
}

/// 读取置信度：原生协议在 `answers[q].confidence`，`evaluation-model` 在
/// `providerMetadata.typesafe.confidence`。
fn answer_confidence(answer: &Value) -> Option<f64> {
    answer
        .get("confidence")
        .and_then(Value::as_f64)
        .or_else(|| {
            answer
                .pointer("/providerMetadata/typesafe/confidence")
                .and_then(Value::as_f64)
        })
}

/// 解析单题 `score` 答案。
///
/// 原生形状为
/// `{"type":"score","score":<量规位置>,"legend":{索引:标签},"probabilities":{索引:概率},"confidence":..}`；
/// 归一层会额外给 `position`，模拟通道的 `score` 已在传输层折算过量规位置。
///
/// # Errors
///
/// 既无可用概率分布、又无 `position` / `score` 数值字段时返回校验错误。
pub fn parse_jev_score(answer: &Value, levels: usize) -> AppResult<JevScore> {
    let raw_probabilities = answer.get("probabilities").and_then(Value::as_object);
    let legend = answer.get("legend").and_then(Value::as_object);
    // legend 存在时把索引键换成 criteria 标签，便于审计与人工核对。
    let probabilities = raw_probabilities
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    let probability = value.as_f64()?;
                    let label = legend
                        .and_then(|legend| legend.get(key))
                        .and_then(Value::as_str)
                        .unwrap_or(key)
                        .to_owned();
                    Some((label, probability))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let position = raw_probabilities
        .and_then(expected_position)
        .or_else(|| answer.get("position").and_then(Value::as_f64))
        .or_else(|| answer.get("score").and_then(Value::as_f64))
        .ok_or_else(|| {
            AppError::validation(
                "JEV_SCORE_MISSING",
                "Jev score answer has no usable gauge position",
            )
        })?;
    Ok(JevScore {
        position,
        level: level_from_position(position, levels),
        confidence: answer_confidence(answer),
        probabilities,
        emulated: answer
            .get("emulated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_rounds_into_level_and_clamps() {
        let cases = [
            (0.04_f64, 0_u8),
            (0.31, 0),
            (0.5, 1),
            (2.58, 3),
            (3.21, 3),
            (4.6, 5),
            (9.0, 5),
            (-3.0, 0),
            (f64::NAN, 0),
        ];
        for (position, expected) in cases {
            assert_eq!(
                level_from_position(position, 6),
                expected,
                "position={position}"
            );
        }
        assert_eq!(level_from_position(2.0, 0), 0, "levels=0 不得 panic");
    }

    #[test]
    fn native_legend_shape_maps_labels_and_uses_expectation() {
        // opencode / commandcode 实测形状：只有 score + legend + 索引键概率。
        let answer = json!({
            "type": "score",
            "score": 3.7,
            "legend": { "0": "0 = 无", "3": "3 = 有", "4": "4 = 高" },
            "probabilities": { "0": 0.0, "3": 0.41, "4": 0.46, "5": 0.13 },
            "confidence": 0.64
        });
        let score = parse_jev_score(&answer, 6).expect("score parses");
        // 期望 = (3*0.41 + 4*0.46 + 5*0.13) / 1.0 = 3.72
        assert!(
            (score.position - 3.72).abs() < 1e-9,
            "实际 {}",
            score.position
        );
        assert_eq!(score.level, 4);
        assert_eq!(score.confidence, Some(0.64));
        assert!(!score.emulated);
        let labels: Vec<&str> = score
            .probabilities
            .iter()
            .map(|(l, _)| l.as_str())
            .collect();
        assert!(
            labels.contains(&"4 = 高"),
            "索引键须换成 legend 标签：{labels:?}"
        );
        assert!(
            labels.contains(&"5"),
            "legend 缺失的索引保留原键：{labels:?}"
        );
    }

    #[test]
    fn normalized_gateway_shape_falls_back_to_position() {
        let answer = json!({
            "type": "score",
            "position": 3.21,
            "score": 0.64,
            "probabilities": { "0 = 无": 0.0, "3 = 有": 0.79, "4 = 高": 0.17 },
            "confidence": 0.84
        });
        let score = parse_jev_score(&answer, 6).expect("score parses");
        assert!(
            (score.position - 3.21).abs() < 1e-9,
            "标签键不可解析为索引，须回退 position：{}",
            score.position
        );
        assert_eq!(score.level, 3);
    }

    #[test]
    fn evaluation_model_confidence_lives_in_provider_metadata() {
        let answer = json!({
            "type": "score",
            "score": 4.95,
            "probabilities": { "4": 0.03, "5": 0.97 },
            "providerMetadata": { "typesafe": { "confidence": 0.98 } }
        });
        let score = parse_jev_score(&answer, 6).expect("score parses");
        assert_eq!(score.confidence, Some(0.98));
        assert_eq!(score.level, 5);
    }

    #[test]
    fn verification_code_answer_lands_on_zero() {
        let answer = json!({
            "type": "score",
            "score": 0.01,
            "legend": { "0": "无存档价值", "1": "极低" },
            "probabilities": { "0": 1.0, "1": 0.0 },
            "confidence": 1.0
        });
        assert_eq!(parse_jev_score(&answer, 6).expect("parses").level, 0);
    }

    #[test]
    fn emulated_answer_is_flagged() {
        let answer = json!({
            "type": "score",
            "score": 2.0,
            "emulated": true,
            "probabilities": { "1": 0.5, "3": 0.5 }
        });
        let score = parse_jev_score(&answer, 6).expect("parses");
        assert!(score.emulated);
        assert_eq!(score.level, 2);
    }

    #[test]
    fn answer_without_any_gauge_is_rejected() {
        assert!(parse_jev_score(&json!({ "type": "score" }), 6).is_err());
    }
}
