use super::*;

const MAX_SCRIPT_NAME: usize = 512;
const MAX_LIST_ENTRIES: usize = 4_096;
const MAX_SCRIPT_BYTES: usize = 1024 * 1024;

enum ActiveExpectation<'a> {
    Unchecked,
    Snapshot(Option<&'a str>),
}

impl ManageSieveClient {
    /// 以新版本名上传和激活，原脚本始终保留。
    ///
    /// # Errors
    ///
    /// 名称无效、鉴权、校验或上传失败时返回错误。激活结果由返回快照表达。
    pub async fn deploy_script(
        &self,
        username: &str,
        password: &str,
        base_name: &str,
        script: &str,
        expected_active: Option<Option<&str>>,
    ) -> AppResult<ManageSieveDeployment> {
        validate_name(base_name)?;
        if base_name.len() > 64 {
            return Err(AppError::validation(
                "MANAGESIEVE_NAME_TOO_LONG",
                "版本名前缀不能超过 64 字节",
            ));
        }
        let version = format!("{base_name}-{}", uuid::Uuid::new_v4().simple());
        let mut stream = phase(
            self.config.timeout,
            self.authenticated_session(username, password),
        )
        .await?;
        let expected_active =
            expected_active.map_or(ActiveExpectation::Unchecked, ActiveExpectation::Snapshot);
        let report = self
            .deploy_version_on_stream(&mut stream, &version, script, expected_active)
            .await?;
        Ok(self.recheck_unknown(username, password, report).await)
    }

    /// 读取远端完整脚本清单，可用于重启后的状态核对。
    ///
    /// # Errors
    ///
    /// 连接、鉴权、超时或清单格式异常时返回错误。
    pub async fn list_scripts(
        &self,
        username: &str,
        password: &str,
    ) -> AppResult<Vec<ManageSieveScript>> {
        let mut stream = phase(
            self.config.timeout,
            self.authenticated_session(username, password),
        )
        .await?;
        phase(self.config.timeout, list_scripts(&mut stream)).await
    }

    /// 读取当前远端激活脚本及其内容，供部署前比较。
    ///
    /// # Errors
    ///
    /// 不能读取快照或快照在查询中变化时返回错误。
    pub async fn active_script_snapshot(
        &self,
        username: &str,
        password: &str,
    ) -> AppResult<Option<(String, String)>> {
        let mut stream = phase(
            self.config.timeout,
            self.authenticated_session(username, password),
        )
        .await?;
        let scripts = phase(self.config.timeout, list_scripts(&mut stream)).await?;
        let Some(active) = active_script(&scripts) else {
            return Ok(None);
        };
        let script = phase(self.config.timeout, get_script(&mut stream, &active)).await?;
        let after = phase(self.config.timeout, list_scripts(&mut stream)).await?;
        if active_script(&after).as_deref() != Some(active.as_str()) {
            return Err(protocol_error(
                "MANAGESIEVE_SNAPSHOT_CHANGED",
                "远端激活脚本在读取过程中变化",
            ));
        }
        Ok(Some((active, script)))
    }

    /// 仅当远端激活脚本与调用方快照一致时，切换到已存在的版本。
    ///
    /// # Errors
    ///
    /// 名称无效、鉴权或快照读取失败时返回错误。
    pub async fn restore_script(
        &self,
        username: &str,
        password: &str,
        expected_active: Option<&str>,
        target: &str,
    ) -> AppResult<ManageSieveDeployment> {
        validate_name(target)?;
        if let Some(expected) = expected_active {
            validate_name(expected)?;
        }
        let mut stream = phase(
            self.config.timeout,
            self.authenticated_session(username, password),
        )
        .await?;
        let report = self
            .restore_on_stream(&mut stream, expected_active, target)
            .await?;
        Ok(self.recheck_unknown(username, password, report).await)
    }

    async fn restore_on_stream(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        expected_active: Option<&str>,
        target: &str,
    ) -> AppResult<ManageSieveDeployment> {
        let scripts = phase(self.config.timeout, list_scripts(stream)).await?;
        let remote = active_script(&scripts);
        let previous = expected_active.map(str::to_owned);
        if remote != previous {
            return Ok(receipt(
                target,
                previous,
                remote,
                ManageSieveActivation::Conflict,
            ));
        }
        if !scripts.iter().any(|entry| entry.name == target) {
            return Ok(receipt(
                target,
                previous,
                remote,
                ManageSieveActivation::Rejected,
            ));
        }
        Ok(self.activate(stream, target, previous).await)
    }

    async fn deploy_version_on_stream(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        target: &str,
        script: &str,
        expected_active: ActiveExpectation<'_>,
    ) -> AppResult<ManageSieveDeployment> {
        validate_name(target)?;
        let before = phase(self.config.timeout, list_scripts(stream)).await?;
        let previous = active_script(&before);
        if let ActiveExpectation::Snapshot(expected) = expected_active
            && previous.as_deref() != expected
        {
            return Ok(receipt(
                target,
                expected.map(str::to_owned),
                previous,
                ManageSieveActivation::Conflict,
            ));
        }
        if before.iter().any(|entry| entry.name == target) {
            return Err(AppError::validation(
                "MANAGESIEVE_VERSION_EXISTS",
                "版本名已存在，上传已停止",
            ));
        }
        phase(self.config.timeout, self.checkscript(stream, script)).await?;
        phase(self.config.timeout, self.putscript(stream, target, script)).await?;
        let after = phase(self.config.timeout, list_scripts(stream)).await?;
        let active = active_script(&after);
        if active != previous {
            return Ok(receipt(
                target,
                previous,
                active,
                ManageSieveActivation::Conflict,
            ));
        }
        if !after.iter().any(|entry| entry.name == target) {
            return Ok(receipt(
                target,
                previous,
                active,
                ManageSieveActivation::Rejected,
            ));
        }
        Ok(self.activate(stream, target, previous).await)
    }

    async fn activate(
        &self,
        stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
        target: &str,
        previous: Option<String>,
    ) -> ManageSieveDeployment {
        let attempt = phase(self.config.timeout, async {
            write_line(stream, setactive_command(target).trim_end()).await?;
            let line = read_crlf_line(stream).await?;
            parse_response_status(&line).ok_or_else(|| {
                protocol_error(
                    "MANAGESIEVE_ACTIVATION_RESPONSE_INVALID",
                    "激活响应缺少有效状态",
                )
            })
        })
        .await;
        let rejected = matches!(attempt, Ok(ManageSieveStatus::No { .. }));
        if let Ok(scripts) = phase(self.config.timeout, list_scripts(stream)).await {
            let active = active_script(&scripts);
            let status = if active.as_deref() == Some(target) {
                ManageSieveActivation::Active
            } else if rejected && active == previous {
                ManageSieveActivation::Rejected
            } else {
                ManageSieveActivation::Conflict
            };
            receipt(target, previous, active, status)
        } else if rejected {
            // 明确 NO 未执行请求，无法再确认远端是否有其它会话修改。
            receipt(target, previous, None, ManageSieveActivation::Rejected)
        } else {
            receipt(target, previous, None, ManageSieveActivation::Unknown)
        }
    }

    async fn recheck_unknown(
        &self,
        username: &str,
        password: &str,
        mut report: ManageSieveDeployment,
    ) -> ManageSieveDeployment {
        if report.status == ManageSieveActivation::Unknown
            && let Ok(scripts) = self.list_scripts(username, password).await
        {
            report.active = active_script(&scripts);
            report.status = if report.active.as_deref() == Some(&report.script_name) {
                ManageSieveActivation::Active
            } else {
                ManageSieveActivation::Conflict
            };
        }
        report
    }
}

fn receipt(
    name: &str,
    previous_active: Option<String>,
    active: Option<String>,
    status: ManageSieveActivation,
) -> ManageSieveDeployment {
    ManageSieveDeployment {
        script_name: name.to_owned(),
        previous_active,
        active,
        status,
    }
}

fn active_script(scripts: &[ManageSieveScript]) -> Option<String> {
    scripts
        .iter()
        .find(|script| script.active)
        .map(|script| script.name.clone())
}

async fn phase<T>(
    timeout: Duration,
    operation: impl std::future::Future<Output = AppResult<T>>,
) -> AppResult<T> {
    tokio::time::timeout(timeout, operation)
        .await
        .map_err(|_| network_error("MANAGESIEVE_COMMAND_TIMEOUT", "ManageSieve 命令超时"))?
}

pub(crate) fn validate_name(name: &str) -> AppResult<()> {
    if name.trim().is_empty() || name.len() > MAX_SCRIPT_NAME || name.chars().any(char::is_control)
    {
        return Err(AppError::validation(
            "MANAGESIEVE_NAME_INVALID",
            "脚本名为空、过长或含控制字符",
        ));
    }
    Ok(())
}

async fn read_crlf_line(stream: &mut (impl AsyncReadExt + Unpin)) -> AppResult<String> {
    let mut line = Vec::new();
    while line.len() < 8_192 {
        let byte = stream
            .read_u8()
            .await
            .map_err(|error| network_error("MANAGESIEVE_READ_FAILED", error.to_string()))?;
        line.push(byte);
        if line.ends_with(b"\r\n") {
            line.truncate(line.len() - 2);
            return String::from_utf8(line)
                .map_err(|error| protocol_error("MANAGESIEVE_INVALID_UTF8", error.to_string()));
        }
    }
    Err(protocol_error(
        "MANAGESIEVE_LONG_LINE",
        "ManageSieve 返回的单行超过限制",
    ))
}

async fn list_scripts(
    stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
) -> AppResult<Vec<ManageSieveScript>> {
    write_line(stream, "LISTSCRIPTS").await?;
    let mut scripts = Vec::new();
    while scripts.len() <= MAX_LIST_ENTRIES {
        let line = read_crlf_line(stream).await?;
        match parse_response_status(&line) {
            Some(ManageSieveStatus::Ok) => return Ok(scripts),
            Some(_) => {
                return Err(protocol_error(
                    "MANAGESIEVE_LIST_REJECTED",
                    "无法读取 ManageSieve 远端脚本清单",
                ));
            }
            None => {}
        }
        let (name, tail) = if let Some(count) = line
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
        {
            let count = count
                .parse::<usize>()
                .ok()
                .filter(|count| *count <= MAX_SCRIPT_NAME)
                .ok_or_else(|| {
                    protocol_error("MANAGESIEVE_LIST_INVALID", "脚本名称文字长度无效")
                })?;
            let mut name = vec![0; count];
            stream
                .read_exact(&mut name)
                .await
                .map_err(|error| network_error("MANAGESIEVE_READ_FAILED", error.to_string()))?;
            let name = String::from_utf8(name)
                .map_err(|error| protocol_error("MANAGESIEVE_INVALID_UTF8", error.to_string()))?;
            (name, read_crlf_line(stream).await?)
        } else {
            quoted_script(&line)?
        };
        let active = match tail.trim() {
            "" => false,
            atom if atom.eq_ignore_ascii_case("ACTIVE") => true,
            _ => {
                return Err(protocol_error(
                    "MANAGESIEVE_LIST_INVALID",
                    "远端脚本激活标记无效",
                ));
            }
        };
        if scripts
            .iter()
            .any(|entry: &ManageSieveScript| entry.name == name || (active && entry.active))
        {
            return Err(protocol_error(
                "MANAGESIEVE_LIST_INVALID",
                "远端清单出现重复名称或多个激活脚本",
            ));
        }
        scripts.push(ManageSieveScript { name, active });
    }
    Err(protocol_error(
        "MANAGESIEVE_LIST_TOO_LARGE",
        "远端脚本数量超过核对限制",
    ))
}

fn quoted_script(line: &str) -> AppResult<(String, String)> {
    let mut chars = line.strip_prefix('"').unwrap_or_default().chars();
    let mut name = String::new();
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some(character @ ('"' | '\\')) => name.push(character),
                _ => break,
            },
            '"' => return Ok((name, chars.as_str().to_owned())),
            character => name.push(character),
        }
    }
    Err(protocol_error(
        "MANAGESIEVE_LIST_INVALID",
        "远端脚本名称格式无效",
    ))
}

async fn get_script(
    stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
    name: &str,
) -> AppResult<String> {
    validate_name(name)?;
    write_line(stream, &format!("GETSCRIPT \"{}\"", escape_quoted(name))).await?;
    let line = read_crlf_line(stream).await?;
    let script = if let Some(count) = line
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
    {
        let count = count
            .parse::<usize>()
            .ok()
            .filter(|count| *count <= MAX_SCRIPT_BYTES)
            .ok_or_else(|| {
                protocol_error("MANAGESIEVE_SCRIPT_TOO_LARGE", "脚本超过 1 MiB 或长度无效")
            })?;
        let mut bytes = vec![0; count];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|error| network_error("MANAGESIEVE_READ_FAILED", error.to_string()))?;
        if !read_crlf_line(stream).await?.is_empty() {
            return Err(protocol_error(
                "MANAGESIEVE_SCRIPT_INVALID",
                "脚本字面量尾部无效",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| protocol_error("MANAGESIEVE_INVALID_UTF8", error.to_string()))?
    } else {
        let (script, remaining) = quoted_script(&line)?;
        if !remaining.trim().is_empty() {
            return Err(protocol_error(
                "MANAGESIEVE_SCRIPT_INVALID",
                "脚本字符串尾部无效",
            ));
        }
        script
    };
    let status = read_crlf_line(stream).await?;
    if !matches!(parse_response_status(&status), Some(ManageSieveStatus::Ok)) {
        return Err(protocol_error(
            "MANAGESIEVE_GETSCRIPT_REJECTED",
            "服务端未确认脚本读取",
        ));
    }
    Ok(script)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    fn client() -> ManageSieveClient {
        ManageSieveClient::new(ManageSieveConfig {
            host: "fake".to_owned(),
            port: MANAGESIEVE_PORT,
            timeout: Duration::from_secs(2),
        })
    }

    #[tokio::test]
    async fn deploy_preserves_existing_script_and_verifies_success_rejection_and_lost_response() {
        for (answer, expected) in [
            (Some("OK\r\n"), ManageSieveActivation::Active),
            (
                Some("NO (TRYLATER) \"busy\"\r\n"),
                ManageSieveActivation::Rejected,
            ),
            (None, ManageSieveActivation::Unknown),
        ] {
            let (mut peer, mut server) = duplex(4_096);
            let mock = tokio::spawn(async move {
                assert_eq!(read_crlf_line(&mut server).await.unwrap(), "LISTSCRIPTS");
                server
                    .write_all(b"{3}\r\nold ACTIVE\r\nOK\r\n")
                    .await
                    .unwrap();
                assert_eq!(
                    read_crlf_line(&mut server).await.unwrap(),
                    "CHECKSCRIPT {5+}"
                );
                assert_eq!(read_crlf_line(&mut server).await.unwrap(), "stop;");
                server.write_all(b"OK\r\n").await.unwrap();
                assert_eq!(
                    read_crlf_line(&mut server).await.unwrap(),
                    "PUTSCRIPT \"new\" {5+}"
                );
                assert_eq!(read_crlf_line(&mut server).await.unwrap(), "stop;");
                server.write_all(b"OK\r\n").await.unwrap();
                assert_eq!(read_crlf_line(&mut server).await.unwrap(), "LISTSCRIPTS");
                server
                    .write_all(b"\"old\" ACTIVE\r\n\"new\"\r\nOK\r\n")
                    .await
                    .unwrap();
                assert_eq!(
                    read_crlf_line(&mut server).await.unwrap(),
                    "SETACTIVE \"new\""
                );
                if let Some(answer) = answer {
                    server.write_all(answer.as_bytes()).await.unwrap();
                    assert_eq!(read_crlf_line(&mut server).await.unwrap(), "LISTSCRIPTS");
                    let list = if answer.starts_with("OK") {
                        b"\"old\"\r\n\"new\" ACTIVE\r\nOK\r\n".as_slice()
                    } else {
                        b"\"old\" ACTIVE\r\n\"new\"\r\nOK\r\n".as_slice()
                    };
                    server.write_all(list).await.unwrap();
                }
            });
            let report = client()
                .deploy_version_on_stream(
                    &mut peer,
                    "new",
                    "stop;",
                    ActiveExpectation::Snapshot(Some("old")),
                )
                .await
                .unwrap();
            assert_eq!(report.previous_active.as_deref(), Some("old"));
            assert_eq!(report.status, expected);
            mock.await.unwrap();
        }
    }

    #[tokio::test]
    async fn stale_restore_guard_never_sends_activation() {
        let (mut peer, mut server) = duplex(4_096);
        let mock = tokio::spawn(async move {
            assert_eq!(read_crlf_line(&mut server).await.unwrap(), "LISTSCRIPTS");
            server
                .write_all(b"\"old\"\r\n\"other\" ACTIVE\r\nOK\r\n")
                .await
                .unwrap();
            assert!(read_crlf_line(&mut server).await.is_err());
        });
        let report = client()
            .restore_on_stream(&mut peer, Some("new"), "old")
            .await
            .unwrap();
        assert_eq!(report.status, ManageSieveActivation::Conflict);
        assert_eq!(report.active.as_deref(), Some("other"));
        drop(peer);
        mock.await.unwrap();
    }

    #[tokio::test]
    async fn stale_deploy_preview_never_uploads_script() {
        let (mut peer, mut server) = duplex(4_096);
        let mock = tokio::spawn(async move {
            assert_eq!(read_crlf_line(&mut server).await.unwrap(), "LISTSCRIPTS");
            server
                .write_all(b"\"other\" ACTIVE\r\nOK\r\n")
                .await
                .unwrap();
            assert!(read_crlf_line(&mut server).await.is_err());
        });
        let report = client()
            .deploy_version_on_stream(&mut peer, "new", "stop;", ActiveExpectation::Snapshot(None))
            .await
            .unwrap();
        assert_eq!(report.status, ManageSieveActivation::Conflict);
        assert_eq!(report.active.as_deref(), Some("other"));
        drop(peer);
        mock.await.unwrap();
    }

    #[test]
    fn script_names_reject_controls_before_command_construction() {
        assert!(validate_name("版本名").is_ok());
        assert!(validate_name("控制\r\n字符").is_err());
        assert!(validate_name("空\0字节").is_err());
    }

    #[tokio::test]
    async fn script_snapshot_reads_literal_body_before_terminal_status() {
        let (mut peer, mut server) = duplex(4_096);
        let mock = tokio::spawn(async move {
            assert_eq!(
                read_crlf_line(&mut server).await.unwrap(),
                "GETSCRIPT \"old\""
            );
            server
                .write_all(b"{11}\r\n# OK\r\nkeep;\r\nOK\r\n")
                .await
                .unwrap();
        });
        assert_eq!(get_script(&mut peer, "old").await.unwrap(), "# OK\r\nkeep;");
        mock.await.unwrap();
    }
}
