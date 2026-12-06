use super::*;

/// 列出发信身份。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn identity_list(request: IdentityListRequestDto) -> Result<Vec<IdentityDto>, String> {
    let IdentityListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    Ok(
        with_db_read_async(move |store| store.list_identities(account_id))
            .await?
            .into_iter()
            .map(IdentityDto::from_identity)
            .collect(),
    )
}

/// 新增或更新发信身份。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn identity_upsert(request: IdentityUpsertRequestDto) -> Result<IdentityDto, String> {
    let identity = request.into_identity()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_identity(&identity)
        .map_err(|error| error.to_string())?;
    Ok(IdentityDto::from_identity(identity))
}

/// 删除发信身份。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn identity_delete(request: IdentityDeleteRequestDto) -> Result<(), String> {
    let IdentityDeleteRequestDto { identity_id } = request;
    let identity_id = Uuid::parse_str(&identity_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_identity(identity_id)
        .map_err(|error| error.to_string())
}

/// 新增或更新签名。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn signature_upsert(request: SignatureUpsertRequestDto) -> Result<SignatureDto, String> {
    let signature = request.into_signature()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_signature(&signature)
        .map_err(|error| error.to_string())?;
    Ok(SignatureDto::from_signature(signature))
}

/// 列出签名。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn signature_list(request: SignatureListRequestDto) -> Result<Vec<SignatureDto>, String> {
    let account_id_raw = request.account_id;
    let account_id = Uuid::parse_str(&account_id_raw).map_err(|error| error.to_string())?;
    Ok(
        with_db_read_async(move |store| store.list_signatures(account_id))
            .await?
            .into_iter()
            .map(SignatureDto::from_signature)
            .collect(),
    )
}

/// 新增或更新模板。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn template_upsert(request: TemplateUpsertRequestDto) -> Result<TemplateDto, String> {
    let template = request.into_template()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_mail_template(&template)
        .map_err(|error| error.to_string())?;
    Ok(TemplateDto::from_template(template))
}

/// 列出模板。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn template_list(request: TemplateListRequestDto) -> Result<Vec<TemplateDto>, String> {
    let TemplateListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    Ok(
        with_db_read_async(move |store| store.list_mail_templates(account_id))
            .await?
            .into_iter()
            .map(TemplateDto::from_template)
            .collect(),
    )
}

/// 渲染模板。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn template_render(
    request: TemplateRenderRequestDto,
) -> Result<TemplateRenderDto, String> {
    let TemplateRenderRequestDto {
        template_id,
        variables,
    } = request;
    let template_id = Uuid::parse_str(&template_id).map_err(|error| error.to_string())?;
    let template = with_db_read_async(move |store| store.mail_template(template_id))
        .await?
        .ok_or_else(|| format!("mail template not found: {template_id}"))?;
    let rendered = render_mail_template(
        &template.subject,
        &template.text_body,
        template.html_body.as_deref(),
        &variables,
    );
    Ok(TemplateRenderDto {
        subject: rendered.subject,
        text_body: rendered.text_body,
        html_body: rendered.html_body,
        unresolved_variables: rendered.unresolved_variables,
    })
}
