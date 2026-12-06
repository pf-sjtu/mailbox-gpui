use super::*;

/// 列出某账户的过滤规则。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn mail_rule_list(request: MailRuleListRequestDto) -> Result<Vec<MailRuleDto>, String> {
    let MailRuleListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    Ok(
        with_db_read_async(move |store| store.list_mail_rules(account_id))
            .await?
            .into_iter()
            .map(MailRuleDto::from_rule)
            .collect(),
    )
}

/// 新建/更新一条过滤规则。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn mail_rule_upsert(request: MailRuleUpsertRequestDto) -> Result<MailRuleDto, String> {
    let rule = build_mail_rule(request)?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_mail_rule(&rule)
        .map_err(|error| error.to_string())?;
    Ok(MailRuleDto::from_rule(rule))
}

/// 删除一条过滤规则。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn mail_rule_delete(request: MailRuleDeleteRequestDto) -> Result<bool, String> {
    let MailRuleDeleteRequestDto { id } = request;
    let id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_mail_rule(id)
        .map_err(|error| error.to_string())
}

/// 编译可部署的服务端规则，同时列出需在本地运行的规则。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn sieve_compile(request: SieveCompileRequestDto) -> Result<SieveCompileDto, String> {
    let SieveCompileRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    compile_server_rules(&store, account_id)
}

/// 把账户规则编译为 Sieve 并经 `ManageSieve` 真实部署（STARTTLS + SASL PLAIN + CHECK/PUT/SETACTIVE）。
///
/// IMAP 密码从 keyring 读取作为 SASL 凭据；服务端不支持 STARTTLS 时报错。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn sieve_deploy(request: SieveDeployRequestDto) -> Result<SieveDeployDto, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    let SieveDeployRequestDto {
        account_id,
        sieve_host,
        sieve_port,
        username,
        script_name,
        snapshot,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let script_name = script_name.unwrap_or_else(|| "mailbox-rules".to_owned());
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = require_account_server_write(&store, &config, account_id)?;
    let (sieve_host, sieve_port, username) =
        resolve_managesieve_endpoint(&store, &account, &sieve_host, sieve_port, &username)?;
    let compiled = compile_server_rules(&store, account_id)?;
    if snapshot
        .as_ref()
        .is_some_and(|snapshot| snapshot.proposed_script != compiled.script)
    {
        return Err("本地规则已变化，请重新比较 Sieve 脚本后再部署。".to_owned());
    }
    if compiled.rule_count == 0 {
        return Err("没有可部署的服务端规则。远端激活脚本保持原状。".to_owned());
    }
    let (client, secret) = sieve_client(&store, account_id, sieve_host, sieve_port)?;
    drop(store);
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    crate::require_app_unlocked()?;
    let expected_active = snapshot
        .as_ref()
        .map(|snapshot| snapshot.active_script_name.as_deref());
    let result = client
        .deploy_script(
            &username,
            &secret,
            &script_name,
            &compiled.script,
            expected_active,
        )
        .await
        .map_err(|error| error.to_string())?;
    Ok(SieveDeployDto {
        script_name: result.script_name,
        rule_count: compiled.rule_count,
        deployed: result.status == mailbox_backends::managesieve::ManageSieveActivation::Active,
        previous_active: result.previous_active,
        active: result.active,
        status: result.status,
        local_only_rules: compiled.local_only_rules,
    })
}

/// 列出脚本列表。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn sieve_list_scripts(
    request: SieveCompileRequestDto,
) -> Result<Vec<mailbox_backends::managesieve::ManageSieveScript>, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or("账户不存在")?;
    let (host, port, username) = resolve_managesieve_endpoint(&store, &account, "", None, "")?;
    let (client, secret) = sieve_client(&store, account_id, host, port)?;
    drop(store);
    client
        .list_scripts(&username, &secret)
        .await
        .map_err(|error| error.to_string())
}

/// 恢复Sieve。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn sieve_restore(
    request: SieveRestoreRequestDto,
) -> Result<mailbox_backends::managesieve::ManageSieveDeployment, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = require_account_server_write(&store, &config, account_id)?;
    let (host, port, username) = resolve_managesieve_endpoint(&store, &account, "", None, "")?;
    let (client, secret) = sieve_client(&store, account_id, host, port)?;
    drop(store);
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    crate::require_app_unlocked()?;
    client
        .restore_script(
            &username,
            &secret,
            request.expected_active.as_deref(),
            &request.target,
        )
        .await
        .map_err(|error| error.to_string())
}

/// 比较Sieve。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn sieve_diff(request: SieveCompileRequestDto) -> Result<SieveDiffDto, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or("账户不存在")?;
    let proposed = compile_server_rules(&store, account_id)?;
    let (host, port, username) = resolve_managesieve_endpoint(&store, &account, "", None, "")?;
    let (client, secret) = sieve_client(&store, account_id, host, port)?;
    drop(store);
    let (active_script_name, active_script) = client
        .active_script_snapshot(&username, &secret)
        .await
        .map_err(|error| error.to_string())?
        .map_or((None, None), |(name, script)| (Some(name), Some(script)));
    let changed = active_script
        .as_ref()
        .is_none_or(|script| !script.lines().eq(proposed.script.lines()));
    Ok(SieveDiffDto {
        active_script_name,
        active_script,
        proposed,
        changed,
    })
}

fn sieve_client(
    store: &MailboxStore,
    account_id: Uuid,
    host: String,
    port: u16,
) -> Result<(mailbox_backends::ManageSieveClient, String), String> {
    let secret = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ImapPassword,
        ))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "imap password not found for managesieve auth".to_owned())?;
    let proxy = store
        .account_proxy_config(account_id)
        .map_err(|error| error.to_string())?;
    let password = if proxy.is_some() {
        AppSecretStore
            .get_secret(&CredentialTarget::new(
                account_id,
                CredentialKind::ProxyPassword,
            ))
            .map_err(|error| error.to_string())?
    } else {
        None
    };
    let client = mailbox_backends::ManageSieveClient::with_account_proxy(
        mailbox_backends::ManageSieveConfig {
            host,
            port,
            timeout: Duration::from_secs(30),
        },
        proxy.as_ref(),
        password,
    );
    Ok((client, secret))
}

fn compile_server_rules(store: &MailboxStore, account_id: Uuid) -> Result<SieveCompileDto, String> {
    use mailbox_core::RuleActionKind;
    let rules = store
        .list_mail_rules(account_id)
        .map_err(|error| error.to_string())?;
    let folders = store
        .list_folders(account_id)
        .map_err(|error| error.to_string())?;
    let mut deployable = Vec::new();
    let mut local_only_rules = Vec::new();
    for mut rule in rules.into_iter().filter(|rule| rule.enabled) {
        let server_capable = rule.actions.iter_mut().all(|action| match action.kind {
            RuleActionKind::SetCategory
            | RuleActionKind::SkipNotification
            | RuleActionKind::MarkJunk => false,
            RuleActionKind::MoveToFolder | RuleActionKind::CopyToFolder => {
                let id = Uuid::parse_str(&action.argument).ok();
                folders
                    .iter()
                    .find(|folder| Some(folder.id) == id || folder.path == action.argument)
                    .is_some_and(|folder| {
                        action.argument.clone_from(&folder.path);
                        !action.argument.chars().any(char::is_control)
                    })
            }
            _ => !action.argument.chars().any(char::is_control),
        });
        if server_capable
            && rule
                .conditions
                .iter()
                .all(|condition| !condition.value.chars().any(char::is_control))
        {
            deployable.push(rule);
        } else {
            local_only_rules.push(rule.name);
        }
    }
    Ok(SieveCompileDto {
        script: mailbox_core::compile_rules_to_sieve(&deployable),
        rule_count: deployable.len(),
        local_only_rules,
    })
}

/// `ManageSieve` 只连账户已保存的 IMAP 主机（默认 4190）；请求里的主机/用户名必须一致。
pub(crate) fn resolve_managesieve_endpoint(
    store: &MailboxStore,
    account: &Account,
    requested_host: &str,
    requested_port: Option<u16>,
    requested_username: &str,
) -> Result<(String, u16, String), String> {
    if account.protocol != ProtocolKind::ImapSmtp {
        return Err("ManageSieve 仅支持 IMAP/SMTP 账户".to_owned());
    }
    let config = store
        .account_server_config(account.id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("server config missing for account {}", account.id))?;
    let host = config.incoming.host.trim();
    if host.is_empty() {
        return Err("IMAP 主机未配置，无法部署 ManageSieve".to_owned());
    }
    if !requested_host.trim().is_empty() && !requested_host.eq_ignore_ascii_case(host) {
        return Err("ManageSieve 主机必须与账户 IMAP 主机一致，禁止指定其它地址".to_owned());
    }
    if requested_port.is_some_and(|port| port != mailbox_backends::MANAGESIEVE_PORT) {
        return Err("ManageSieve 端口必须为 4190".to_owned());
    }
    let username = config
        .incoming_username
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| account.email.clone());
    if !requested_username.trim().is_empty()
        && requested_username != username
        && !requested_username.eq_ignore_ascii_case(&account.email)
    {
        return Err("ManageSieve 用户名必须与账户登录名一致".to_owned());
    }
    Ok((
        host.to_owned(),
        mailbox_backends::MANAGESIEVE_PORT,
        username,
    ))
}
