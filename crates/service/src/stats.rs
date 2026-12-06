//! 邮件宏观统计 应用命令。

#![allow(clippy::needless_pass_by_value)]
#[allow(clippy::wildcard_imports)]
use super::*;
use crate::read_cancellation::{ReadCancellation, ReadRequest, cancel_request};
use std::time::Instant;
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

const STATS_CACHE_TTL: Duration = Duration::from_secs(30);
static STATS_READ_LANE: Semaphore = Semaphore::const_new(1);
static HEATMAP_CACHE: AsyncMutex<Option<(Instant, MailStatsHeatmapDto)>> =
    AsyncMutex::const_new(None);
static OVERVIEW_CACHE: AsyncMutex<Option<(Instant, MailStatsOverviewDto)>> =
    AsyncMutex::const_new(None);

async fn run_statistics_read<R: Send + 'static>(
    cancellation: &ReadCancellation,
    operation: impl FnOnce(&MailboxStore) -> Result<R, String> + Send + 'static,
) -> Result<R, String> {
    crate::require_app_unlocked()?;
    let permit = cancellation
        .wait(STATS_READ_LANE.acquire())
        .await?
        .map_err(|error| error.to_string())?;
    let cancellation = cancellation.clone();
    crate::platform::spawn_blocking(move || {
        let _permit = permit;
        cancellation.check()?;
        crate::require_app_unlocked()?;
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store =
            MailboxStore::open_app_database_read_only(&paths).map_err(|error| error.to_string())?;
        cancellation.with_sql(&store, operation)
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn cached_statistics_read<R: Clone + Send + 'static>(
    cache: &AsyncMutex<Option<(Instant, R)>>,
    request_id: Option<Uuid>,
    refresh: bool,
    operation: impl FnOnce(&MailboxStore) -> Result<R, String> + Send + 'static,
) -> Result<R, String> {
    let request = ReadRequest::begin(request_id)?;
    crate::require_app_unlocked()?;
    let mut cached = request.cancellation.wait(cache.lock()).await?;
    crate::require_app_unlocked()?;
    request.cancellation.check()?;
    if let Some((updated, value)) = cached.as_ref()
        && !refresh
        && updated.elapsed() < STATS_CACHE_TTL
    {
        return Ok(value.clone());
    }
    let value = run_statistics_read(&request.cancellation, operation).await?;
    crate::require_app_unlocked()?;
    request.cancellation.check()?;
    *cached = Some((Instant::now(), value.clone()));
    Ok(value)
}

/// 邮件统计热力图日期数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsHeatmapDayDto {
    /// 日期。
    pub date: String,
    /// 数量。
    pub count: u32,
}

/// 邮件统计热力图数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsHeatmapDto {
    /// 更新时间（Unix 秒）。
    pub updated_at_epoch: i64,
    /// 开始日期。
    pub start_date: String,
    /// 结束日期。
    pub end_date: String,
    /// 天数。
    pub days: Vec<MailStatsHeatmapDayDto>,
    /// 最大数量。
    pub max_count: u32,
}

/// 邮件统计发件人数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsSenderDto {
    /// 地址。
    pub address: String,
    /// 显示名称。
    pub display_name: Option<String>,
    /// 数量。
    pub count: u32,
    /// 主题列表。
    pub subjects: Vec<String>,
}

/// 邮件统计域名数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsDomainDto {
    /// 域名。
    pub domain: String,
    /// 数量。
    pub count: u32,
}

/// 邮件统计概览数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsOverviewDto {
    /// 更新时间（Unix 秒）。
    pub updated_at_epoch: i64,
    /// 总数收件箱。
    pub total_inbox: u64,
    /// 未读收件箱。
    pub unread_inbox: u64,
    /// 最近最近 7 天。
    pub last_7d: u64,
    /// 最近最近 30 天。
    pub last_30d: u64,
    /// 最近 30 天中有邮件往来的天数。
    pub active_days_30d: u32,
    /// 排名靠前的发件人列表。
    pub top_senders: Vec<MailStatsSenderDto>,
    /// 排名靠前的域名。
    pub top_domains: Vec<MailStatsDomainDto>,
}

/// 邮件统计日期请求参数。
#[derive(Debug, Deserialize)]
pub struct MailStatsDayRequestDto {
    /// 日期。
    pub date: String,
    /// 上限。
    #[serde(default = "default_day_sender_limit")]
    pub limit: u32,
}

fn default_day_sender_limit() -> u32 {
    30
}

/// 邮件统计日期发件人列表数据。
#[derive(Debug, Clone, Serialize)]
pub struct MailStatsDaySendersDto {
    /// 日期。
    pub date: String,
    /// 发件人列表。
    pub senders: Vec<MailStatsSenderDto>,
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// 近 53 周 inbox 热力图。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn mail_stats_heatmap(
    refresh: Option<bool>,
    request_id: Option<Uuid>,
) -> Result<MailStatsHeatmapDto, String> {
    cached_statistics_read(
        &HEATMAP_CACHE,
        request_id,
        refresh.unwrap_or_default(),
        build_heatmap,
    )
    .await
}

fn build_heatmap(store: &MailboxStore) -> Result<MailStatsHeatmapDto, String> {
    let now = now_epoch();
    let end = now.saturating_add(86_400);
    let start = end.saturating_sub(53 * 7 * 86_400);
    let rows = store
        .mail_stats_heatmap_inbox(start, end)
        .map_err(|error| error.to_string())?;
    let max_count = rows.iter().map(|(_, c)| *c).max().unwrap_or(0);
    let days = rows
        .into_iter()
        .map(|(date, count)| MailStatsHeatmapDayDto { date, count })
        .collect::<Vec<_>>();
    let start_date = days
        .first()
        .map_or_else(|| "—".to_owned(), |d| d.date.clone());
    let end_date = days
        .last()
        .map_or_else(|| "—".to_owned(), |d| d.date.clone());
    Ok(MailStatsHeatmapDto {
        updated_at_epoch: now,
        start_date,
        end_date,
        days,
        max_count,
    })
}

/// 读取概览。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn mail_stats_overview(
    refresh: Option<bool>,
    request_id: Option<Uuid>,
) -> Result<MailStatsOverviewDto, String> {
    cached_statistics_read(
        &OVERVIEW_CACHE,
        request_id,
        refresh.unwrap_or_default(),
        build_overview,
    )
    .await
}

fn build_overview(store: &MailboxStore) -> Result<MailStatsOverviewDto, String> {
    let now = now_epoch();
    let overview = store
        .mail_stats_overview_inbox(now)
        .map_err(|error| error.to_string())?;
    Ok(MailStatsOverviewDto {
        updated_at_epoch: now,
        total_inbox: overview.total_inbox,
        unread_inbox: overview.unread_inbox,
        last_7d: overview.last_7d,
        last_30d: overview.last_30d,
        active_days_30d: overview.active_days_30d,
        top_senders: overview
            .top_senders
            .into_iter()
            .map(|s| MailStatsSenderDto {
                address: s.address,
                display_name: s.display_name,
                count: s.count,
                subjects: s.subjects,
            })
            .collect(),
        top_domains: overview
            .top_domains
            .into_iter()
            .map(|d| MailStatsDomainDto {
                domain: d.domain,
                count: d.count,
            })
            .collect(),
    })
}

/// 读取日期发件人列表。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn mail_stats_day_senders(
    request: MailStatsDayRequestDto,
    request_id: Option<Uuid>,
) -> Result<MailStatsDaySendersDto, String> {
    let date = request.date.trim().to_owned();
    if chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").is_err() {
        return Err("invalid date, expect YYYY-MM-DD".to_owned());
    }
    let reading = ReadRequest::begin(request_id)?;
    let result = run_statistics_read(&reading.cancellation, move |store| {
        let senders = store
            .mail_stats_day_senders_inbox(&date, request.limit)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|s| MailStatsSenderDto {
                address: s.address,
                display_name: s.display_name,
                count: s.count,
                subjects: s.subjects,
            })
            .collect();
        Ok(MailStatsDaySendersDto { date, senders })
    })
    .await?;
    crate::require_app_unlocked()?;
    reading.cancellation.check()?;
    Ok(result)
}

/// 取消邮件统计。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
#[allow(clippy::unused_async, reason = "保留原业务入口的异步签名")]
pub async fn mail_stats_cancel(request_id: Uuid) -> Result<(), String> {
    cancel_request(request_id)
}
