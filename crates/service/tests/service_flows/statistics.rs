use super::{account, folder, isolated_profile, message, request};
use chrono::TimeZone as _;
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::stats;
use mailbox_storage::MailboxStore;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn statistics_refresh_uses_current_inbox_and_day_totals() {
    let Some(paths) =
        isolated_profile("statistics::statistics_refresh_uses_current_inbox_and_day_totals")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "stats@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let junk = folder(&store, &owner, "junk", Some(SpecialUse::Junk), None);
    let yesterday = chrono::Local::now().date_naive().pred_opt().unwrap();
    let noon = chrono::Local
        .from_local_datetime(&yesterday.and_hms_opt(12, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp();
    message(&store, &inbox, "Inbox before refresh", noon);
    message(&store, &junk, "Junk excluded", noon);
    let original = stats::mail_stats_overview(None, Some(Uuid::new_v4()))
        .await
        .unwrap();
    assert_eq!(
        (
            original.total_inbox,
            original.unread_inbox,
            original.last_7d
        ),
        (1, 1, 1)
    );

    message(&store, &inbox, "Inbox after refresh", noon);
    let cached = stats::mail_stats_overview(Some(false), None).await.unwrap();
    assert_eq!(cached.total_inbox, 1);
    let refreshed = stats::mail_stats_overview(Some(true), None).await.unwrap();
    assert_eq!(
        (refreshed.total_inbox, refreshed.top_senders[0].count),
        (2, 2)
    );
    assert_eq!(refreshed.top_domains[0].domain, "example.test");
    let heat = stats::mail_stats_heatmap(None, None).await.unwrap();
    assert_eq!(heat.max_count, 2);
    let date = yesterday.to_string();
    assert_eq!(
        heat.days.iter().find(|day| day.date == date).unwrap().count,
        2
    );
    let daily = stats::mail_stats_day_senders(request(json!({"date": date})), None)
        .await
        .unwrap();
    assert_eq!(daily.senders[0].address, "sender@example.test");
    assert_eq!(daily.senders[0].count, 2);
    assert!(
        stats::mail_stats_day_senders(request(json!({"date": "not-a-date"})), None)
            .await
            .is_err()
    );
}
