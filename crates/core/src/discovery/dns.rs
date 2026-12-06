use super::*;

/// 通过系统 DNS 配置获取邮箱相关 SRV 记录。
///
/// # Errors
///
/// 当系统 DNS 配置不可用、DNS 查询失败或超时时返回网络错误。
pub async fn fetch_srv_records(domain: &str, timeout: Duration) -> AppResult<Vec<SrvRecord>> {
    let resolver = system_resolver()?;
    let mut records = Vec::new();
    for (service, query_name) in srv_query_names(domain)? {
        let lookup = tokio::time::timeout(timeout, resolver.srv_lookup(query_name.clone()))
            .await
            .map_err(|_| dns_timeout_error("SRV", &query_name))?
            .map_err(|error| dns_lookup_error("SRV", &query_name, &error))?;
        records.extend(lookup.answers().iter().filter_map(|record| {
            if let RData::SRV(srv) = &record.data {
                Some(SrvRecord {
                    service,
                    priority: srv.priority,
                    weight: srv.weight,
                    target: srv.target.to_utf8(),
                    port: srv.port,
                })
            } else {
                None
            }
        }));
    }
    Ok(records)
}

/// 通过系统 DNS 配置获取 MX 记录。
///
/// # Errors
///
/// 当系统 DNS 配置不可用、DNS 查询失败或超时时返回网络错误。
pub async fn fetch_mx_records(domain: &str, timeout: Duration) -> AppResult<Vec<MxRecord>> {
    let resolver = system_resolver()?;
    let domain = normalize_domain(domain);
    let lookup = tokio::time::timeout(timeout, resolver.mx_lookup(domain.as_str()))
        .await
        .map_err(|_| dns_timeout_error_for_text("MX", &domain))?
        .map_err(|error| dns_lookup_error_for_text("MX", &domain, &error))?;
    let mut records = lookup
        .answers()
        .iter()
        .filter_map(|record| {
            if let RData::MX(mx) = &record.data {
                Some(MxRecord {
                    preference: mx.preference,
                    exchange: mx.exchange.to_utf8().trim_end_matches('.').to_owned(),
                })
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    records.sort_by_key(|record| record.preference);
    Ok(records)
}

/// 从 DNS SRV 候选构造配置。
///
/// # Errors
///
/// 当 SRV 记录不足以同时构造收信与发信配置时返回校验错误。
pub fn resolve_from_srv_records(
    domain: &str,
    records: &[SrvRecord],
) -> AppResult<ResolvedMailProviderConfig> {
    let incoming = best_record(records, &[SrvService::Imaps, SrvService::Imap])
        .ok_or_else(|| missing_srv_record("incoming", domain))?;
    let outgoing = best_record(records, &[SrvService::Smtps, SrvService::Submission])
        .ok_or_else(|| missing_srv_record("outgoing", domain))?;

    Ok(ResolvedMailProviderConfig {
        domain: domain.to_ascii_lowercase(),
        protocol: ProtocolKind::ImapSmtp,
        incoming: srv_to_preset(incoming),
        outgoing: srv_to_preset(outgoing),
        auth_hint: "srv".to_owned(),
        auth_secret_label: None,
        auth_help_url: None,
        used_builtin_preset: false,
    })
}

pub(crate) fn system_resolver() -> AppResult<TokioResolver> {
    TokioResolver::builder_tokio()
        .map_err(|error| AppError::Network {
            code: "DNS_SYSTEM_CONFIG_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?
        .build()
        .map_err(|error| AppError::Network {
            code: "DNS_RESOLVER_BUILD_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })
}

pub(crate) fn srv_query_names(domain: &str) -> AppResult<[(SrvService, Name); 4]> {
    let domain = normalize_domain(domain);
    Ok([
        (
            SrvService::Imaps,
            dns_name(&format!("_imaps._tcp.{domain}"))?,
        ),
        (SrvService::Imap, dns_name(&format!("_imap._tcp.{domain}"))?),
        (
            SrvService::Smtps,
            dns_name(&format!("_smtps._tcp.{domain}"))?,
        ),
        (
            SrvService::Submission,
            dns_name(&format!("_submission._tcp.{domain}"))?,
        ),
    ])
}

pub(crate) fn dns_name(value: &str) -> AppResult<Name> {
    Name::from_ascii(value).map_err(|error| {
        AppError::validation(
            "DNS_NAME_INVALID",
            format!("invalid DNS name {value}: {error}"),
        )
    })
}

pub(crate) fn normalize_domain(domain: &str) -> String {
    domain
        .rsplit_once('@')
        .map_or(domain, |(_, domain)| domain)
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub(crate) fn dns_timeout_error(kind: &str, name: &Name) -> AppError {
    AppError::Network {
        code: format!("DNS_{kind}_TIMEOUT"),
        message: format!("{kind} lookup timed out for {}", name.to_utf8()),
        retryable: true,
    }
}

pub(crate) fn dns_timeout_error_for_text(kind: &str, name: &str) -> AppError {
    AppError::Network {
        code: format!("DNS_{kind}_TIMEOUT"),
        message: format!("{kind} lookup timed out for {name}"),
        retryable: true,
    }
}

pub(crate) fn dns_lookup_error(kind: &str, name: &Name, error: &NetError) -> AppError {
    AppError::Network {
        code: format!("DNS_{kind}_LOOKUP_FAILED"),
        message: format!("{kind} lookup failed for {}: {error}", name.to_utf8()),
        retryable: true,
    }
}

pub(crate) fn dns_lookup_error_for_text(kind: &str, name: &str, error: &NetError) -> AppError {
    AppError::Network {
        code: format!("DNS_{kind}_LOOKUP_FAILED"),
        message: format!("{kind} lookup failed for {name}: {error}"),
        retryable: true,
    }
}

pub(crate) fn best_record<'a>(
    records: &'a [SrvRecord],
    services: &[SrvService],
) -> Option<&'a SrvRecord> {
    records
        .iter()
        .filter(|record| services.contains(&record.service))
        .min_by_key(|record| (record.priority, std::cmp::Reverse(record.weight)))
}

pub(crate) fn srv_to_preset(record: &SrvRecord) -> MailServerPreset {
    MailServerPreset {
        host: record.target.trim_end_matches('.').to_owned(),
        port: record.port,
        security: match record.service {
            SrvService::Imaps | SrvService::Smtps => SocketSecurity::Ssl,
            SrvService::Imap | SrvService::Submission => SocketSecurity::Starttls,
        },
    }
}

pub(crate) fn missing_srv_record(label: &str, domain: &str) -> AppError {
    AppError::Validation {
        code: "SRV_CONFIG_INCOMPLETE".to_owned(),
        message: format!("{label} SRV record is required for {domain}"),
    }
}
