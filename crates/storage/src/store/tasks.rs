use crate::*;

impl MailboxStore {
    /// 新增或更新待办。
    ///
    /// # Errors
    ///
    /// 当校验或写入失败时返回错误。
    pub fn upsert_task(&self, task: &TaskItem) -> AppResult<()> {
        validate_task(task)?;
        self.conn
            .execute(
                "
                INSERT INTO tasks (
                    id, account_id, title, description, due_at_epoch_secs,
                    reminder_at_epoch_secs, priority, status, completed_at_epoch_secs,
                    source_account_id, source_message_id, rev
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    title = excluded.title,
                    description = excluded.description,
                    due_at_epoch_secs = excluded.due_at_epoch_secs,
                    reminder_at_epoch_secs = excluded.reminder_at_epoch_secs,
                    priority = excluded.priority,
                    status = excluded.status,
                    completed_at_epoch_secs = excluded.completed_at_epoch_secs,
                    source_account_id = excluded.source_account_id,
                    source_message_id = excluded.source_message_id,
                    rev = tasks.rev + 1,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    task.id.to_string(),
                    task.account_id.to_string(),
                    task.title.trim(),
                    task.description.as_deref(),
                    task.due_at_epoch_secs,
                    task.reminder_at_epoch_secs,
                    task.priority.as_str(),
                    task.status.as_str(),
                    task.completed_at_epoch_secs,
                    task.source_account_id.map(|id| id.to_string()),
                    task.source_message_id.map(|id| id.to_string()),
                    task.rev,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 读取单个待办。
    ///
    /// # Errors
    ///
    /// 当待办不存在或查询失败时返回错误。
    pub fn task_by_id(&self, task_id: mailbox_core::TaskId) -> AppResult<TaskItem> {
        self.conn
            .query_row(
                task_select_sql("WHERE id = ?1").as_str(),
                [task_id.to_string()],
                task_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => task_not_found(task_id),
                other => storage_error(&other),
            })
    }

    /// 列出账户待办。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_tasks(
        &self,
        account_id: mailbox_core::AccountId,
        include_completed: bool,
    ) -> AppResult<Vec<TaskItem>> {
        let mut sql = task_select_sql("WHERE account_id = ?1");
        if !include_completed {
            sql.push_str(" AND status != 'completed'");
        }
        sql.push_str(
            "
            ORDER BY
                CASE priority WHEN 'high' THEN 0 WHEN 'normal' THEN 1 ELSE 2 END,
                due_at_epoch_secs IS NULL,
                due_at_epoch_secs,
                title COLLATE NOCASE
            ",
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], task_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 标记待办完成。
    ///
    /// # Errors
    ///
    /// 当待办不存在或更新失败时返回错误。
    pub fn complete_task(
        &self,
        task_id: mailbox_core::TaskId,
        completed_at_epoch_secs: i64,
    ) -> AppResult<()> {
        self.update_task_status(
            task_id,
            TaskStatus::Completed,
            Some(completed_at_epoch_secs),
        )
    }

    /// 重新打开待办。
    ///
    /// # Errors
    ///
    /// 当待办不存在或更新失败时返回错误。
    pub fn reopen_task(&self, task_id: mailbox_core::TaskId) -> AppResult<()> {
        self.update_task_status(task_id, TaskStatus::Open, None)
    }

    /// 从邮件创建待办并保存回链。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn create_task_from_message(
        &self,
        message_id: mailbox_core::MessageId,
        due_at_epoch_secs: Option<i64>,
        priority: TaskPriority,
    ) -> AppResult<TaskItem> {
        let message = self.message_envelope(message_id)?;
        let task = TaskItem {
            id: uuid::Uuid::new_v4(),
            account_id: message.account_id,
            title: message.subject,
            description: Some(message.snippet),
            due_at_epoch_secs,
            reminder_at_epoch_secs: None,
            priority,
            status: TaskStatus::Open,
            completed_at_epoch_secs: None,
            source_account_id: Some(message.account_id),
            source_message_id: Some(message.id),
            rev: 1,
        };
        self.upsert_task(&task)?;
        Ok(task)
    }

    pub(crate) fn update_task_status(
        &self,
        task_id: mailbox_core::TaskId,
        status: TaskStatus,
        completed_at_epoch_secs: Option<i64>,
    ) -> AppResult<()> {
        let affected = self
            .conn
            .execute(
                "
                UPDATE tasks
                SET status = ?1, completed_at_epoch_secs = ?2,
                    rev = rev + 1, updated_at = CURRENT_TIMESTAMP
                WHERE id = ?3
                ",
                (
                    status.as_str(),
                    completed_at_epoch_secs,
                    task_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(task_not_found(task_id));
        }
        Ok(())
    }
}
