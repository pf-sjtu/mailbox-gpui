use super::*;

/// 将请求拆成可独立调度的 writer 工作，调用之间允许其他已排队操作执行。
pub(crate) fn dispatch_message_batch(
    request: &MessageBatchRequestDto,
    mut submit: impl FnMut(MessageBatchRequestDto) -> Result<MessageBatchResultDto, String>,
) -> Result<MessageBatchResultDto, String> {
    // 先校验全部 ID，避免后半段格式错误时前半段已经执行。
    for id in &request.message_ids {
        Uuid::parse_str(id).map_err(|e| e.to_string())?;
    }
    let limit = usize::try_from(request.batch_limit.unwrap_or(1000).clamp(1, 1000)).unwrap_or(1000);
    let count = u32::try_from(request.message_ids.len()).map_err(|e| e.to_string())?;
    let mut merged = MessageBatchResultDto {
        requested_count: count,
        attempted_count: 0,
        success_count: 0,
        failure_count: 0,
        queued_sync_operation_ids: Vec::new(),
        queued_moves: std::collections::HashMap::new(),
        failures: Vec::new(),
    };
    for (chunk_index, ids) in request.message_ids.chunks(limit).enumerate() {
        let action = match &request.action {
            MessageBatchActionDto::MarkRead => MessageBatchActionDto::MarkRead,
            MessageBatchActionDto::MarkUnread => MessageBatchActionDto::MarkUnread,
            MessageBatchActionDto::Delete => MessageBatchActionDto::Delete,
            MessageBatchActionDto::DeletePermanently => MessageBatchActionDto::DeletePermanently,
            MessageBatchActionDto::MarkJunk => MessageBatchActionDto::MarkJunk,
            MessageBatchActionDto::Move { target_folder_id } => MessageBatchActionDto::Move {
                target_folder_id: target_folder_id.clone(),
            },
            MessageBatchActionDto::AddLabels { labels } => MessageBatchActionDto::AddLabels {
                labels: labels.clone(),
            },
            MessageBatchActionDto::RemoveLabels { labels } => MessageBatchActionDto::RemoveLabels {
                labels: labels.clone(),
            },
        };
        let result = match submit(MessageBatchRequestDto {
            message_ids: ids.to_vec(),
            action,
            batch_limit: Some(u32::try_from(limit).unwrap_or(1000)),
        }) {
            Ok(result) => result,
            Err(error) => {
                merged.attempted_count += u32::try_from(ids.len()).unwrap_or(u32::MAX);
                for (index, id) in request.message_ids[chunk_index * limit..]
                    .iter()
                    .enumerate()
                {
                    merged.failure_count += 1;
                    merged.failures.push(MessageBatchFailureDto {
                        message_id: id.clone(),
                        error: if index < ids.len() {
                            format!("批处理停止；本项未确认完成，请刷新后核对：{error}")
                        } else {
                            format!("批处理已停止，未执行后续项：{error}")
                        },
                    });
                }
                return Ok(merged);
            }
        };
        merged.attempted_count += result.attempted_count;
        merged.success_count += result.success_count;
        merged.failure_count += result.failure_count;
        merged
            .queued_sync_operation_ids
            .extend(result.queued_sync_operation_ids);
        merged.failures.extend(result.failures);
        merged.queued_moves.extend(result.queued_moves);
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_dispatch_releases_writer_between_bounded_jobs() {
        let mut sizes = Vec::new();
        let result = dispatch_message_batch(
            &MessageBatchRequestDto {
                message_ids: (0..5).map(|_| Uuid::new_v4().to_string()).collect(),
                action: MessageBatchActionDto::MarkRead,
                batch_limit: Some(2),
            },
            |request| {
                let size = u32::try_from(request.message_ids.len()).unwrap();
                sizes.push(size);
                Ok(MessageBatchResultDto {
                    requested_count: size,
                    attempted_count: size,
                    success_count: size,
                    failure_count: 0,
                    queued_sync_operation_ids: Vec::new(),
                    queued_moves: std::collections::HashMap::new(),
                    failures: Vec::new(),
                })
            },
        )
        .unwrap();
        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(result.success_count, 5);
    }

    #[test]
    fn later_submission_failure_preserves_completed_items() {
        let request = MessageBatchRequestDto {
            message_ids: (0..5).map(|_| Uuid::new_v4().to_string()).collect(),
            action: MessageBatchActionDto::Delete,
            batch_limit: Some(2),
        };
        let mut calls = 0;
        let result = dispatch_message_batch(&request, |request| {
            calls += 1;
            if calls > 1 {
                return Err("writer stopped".into());
            }
            let count = u32::try_from(request.message_ids.len()).unwrap();
            Ok(MessageBatchResultDto {
                requested_count: count,
                attempted_count: count,
                success_count: count,
                failure_count: 0,
                queued_sync_operation_ids: Vec::new(),
                queued_moves: std::collections::HashMap::new(),
                failures: Vec::new(),
            })
        })
        .expect("partial success must remain reviewable");
        assert_eq!(result.success_count, 2);
        assert_eq!(result.failure_count, 3);
        assert_eq!(result.failures.len(), 3);
        assert_eq!(calls, 2);
    }
}
