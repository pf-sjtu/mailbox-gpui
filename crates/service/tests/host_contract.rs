//! 从外部 crate 验证业务调用路径和宿主契约。

use mailbox_service::platform::{
    AppEvent, AppHost, HostCallbacks, block_on, spawn, spawn_blocking,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
#[allow(clippy::too_many_lines, reason = "核验完整业务命令表")]
fn all_business_entries_are_public() {
    let _ = mailbox_service::sync_commands::attachment::message_attachment_get;
    let _ = mailbox_service::sync_commands::attachment::message_attachment_bytes;
    let _ = mailbox_service::sync_commands::attachment::message_attachment_save;
    let _ = mailbox_service::sync_commands::attachment::remote::message_attachment_list;
    let _ = mailbox_service::sync_commands::attachment::message_attachment_cancel;
    let _ = mailbox_service::config_commands::sync_preferences_get;
    let _ = mailbox_service::config_commands::sync_preferences_set;
    let _ = mailbox_service::config_commands::notification_settings_get;
    let _ = mailbox_service::config_commands::notification_settings_set;
    let _ = mailbox_service::runtime::runtime_sync_submit;
    let _ = mailbox_service::runtime::runtime_snapshot;
    let _ = mailbox_service::ai::telemetry::ai_phase_metrics;
    let _ = mailbox_service::runtime::runtime_network_restored;
    let _ = mailbox_service::runtime::runtime_cancel;
    let _ = mailbox_service::system::get_app_config;
    let _ = mailbox_service::system::app_bridge_manifest;
    let _ = mailbox_service::system::database_encryption_status;
    let _ = mailbox_service::system::database_encryption_set;
    let _ = mailbox_service::system::app_lock_status;
    let _ = mailbox_service::system::app_lock_set;
    let _ = mailbox_service::system::app_lock_unlock;
    let _ = mailbox_service::system::app_lock_lock;
    let _ = mailbox_service::system::app_lock_record_activity;
    let _ = mailbox_service::system::open_external_url;
    let _ = mailbox_service::system::theme_preference_get;
    let _ = mailbox_service::system::theme_preference_set;
    let _ = mailbox_service::system::layout_preference_get;
    let _ = mailbox_service::system::layout_preference_set;
    let _ = mailbox_service::system::settings_last_saved_get;
    let _ = mailbox_service::system::settings_touch;
    let _ = mailbox_service::crypto::crypto_key_upsert;
    let _ = mailbox_service::crypto::crypto_key_list;
    let _ = mailbox_service::crypto::crypto_key_set_trust;
    let _ = mailbox_service::crypto::recipient_crypto_capability;
    let _ = mailbox_service::crypto::mail_security_scan;
    let _ = mailbox_service::account::account_resolve_config;
    let _ = mailbox_service::account::account_prepare_add;
    let _ = mailbox_service::account::account_validate_prepared;
    let _ = mailbox_service::account::account_list;
    let _ = mailbox_service::account::account_update_profile;
    let _ = mailbox_service::account::account_set_status;
    let _ = mailbox_service::account::account_reorder;
    let _ = mailbox_service::account::account_remove;
    let _ = mailbox_service::account::account_onboarding_list;
    let _ = mailbox_service::account::account_onboarding_resume;
    let _ = mailbox_service::account::account_onboarding_abort;
    let _ = mailbox_service::account::account_proxy_get;
    let _ = mailbox_service::account::account_proxy_set;
    let _ = mailbox_service::account::account_proxy_clear;
    let _ = mailbox_service::account::identity_list;
    let _ = mailbox_service::account::identity_upsert;
    let _ = mailbox_service::account::identity_delete;
    let _ = mailbox_service::account::signature_list;
    let _ = mailbox_service::account::signature_upsert;
    let _ = mailbox_service::account::template_list;
    let _ = mailbox_service::account::template_render;
    let _ = mailbox_service::account::template_upsert;
    let _ = mailbox_service::account::oauth_begin_auth;
    let _ = mailbox_service::account::oauth_exchange_code;
    let _ = mailbox_service::account::oauth_refresh_access;
    let _ = mailbox_service::folder::folder_list;
    let _ = mailbox_service::folder::folder_unread_counts;
    let _ = mailbox_service::folder::folder_upsert;
    let _ = mailbox_service::folder::folder_set_subscription;
    let _ = mailbox_service::folder::folder_set_special_use;
    let _ = mailbox_service::folder::folder_create;
    let _ = mailbox_service::folder::folder_rename;
    let _ = mailbox_service::folder::folder_move;
    let _ = mailbox_service::folder::folder_delete;
    let _ = mailbox_service::folder::folder_set_color;
    let _ = mailbox_service::folder::saved_search_list;
    let _ = mailbox_service::folder::saved_search_upsert;
    let _ = mailbox_service::folder::saved_search_delete;
    let _ = mailbox_service::folder::sender_filter_list;
    let _ = mailbox_service::folder::sender_filter_upsert;
    let _ = mailbox_service::folder::sender_filter_delete;
    let _ = mailbox_service::folder::mail_spam_signals;
    let _ = mailbox_service::folder::message_mark_not_junk;
    let _ = mailbox_service::folder::junk_cleanup;
    let _ = mailbox_service::folder::spam_bayes_train;
    let _ = mailbox_service::folder::spam_bayes_classify;
    let _ = mailbox_service::rules::mail_rule_list;
    let _ = mailbox_service::rules::mail_rule_upsert;
    let _ = mailbox_service::rules::mail_rule_delete;
    let _ = mailbox_service::rules::sieve_compile;
    let _ = mailbox_service::rules::sieve_deploy;
    let _ = mailbox_service::rules::sieve_list_scripts;
    let _ = mailbox_service::rules::sieve_restore;
    let _ = mailbox_service::rules::sieve_diff;
    let _ = mailbox_service::rules::rule_forward_send;
    let _ = mailbox_service::rules::vacation_reply_send;
    let _ = mailbox_service::rules::rules_preview;
    let _ = mailbox_service::rules::rules_preview_details;
    let _ = mailbox_service::rules::rules_apply_inbox_recent;
    let _ = mailbox_service::rules::forward_target_list;
    let _ = mailbox_service::rules::forward_target_upsert;
    let _ = mailbox_service::rules::forward_target_delete;
    let _ = mailbox_service::rules::vacation_check;
    let _ = mailbox_service::ai::llm_config_get;
    let _ = mailbox_service::ai::llm_config_set;
    let _ = mailbox_service::ai::llm_config_test;
    let _ = mailbox_service::ai::ai_summarize_message;
    let _ = mailbox_service::ai::ai_summarize_thread;
    let _ = mailbox_service::ai::ai_draft_reply;
    let _ = mailbox_service::ai::ai_inbox_summary_start;
    let _ = mailbox_service::ai::ai_inbox_summary_cached;
    let _ = mailbox_service::ai::ai_job_status;
    let _ = mailbox_service::ai::ai_cancel;
    let _ = mailbox_service::ai::deid::deid_config_get;
    let _ = mailbox_service::ai::deid::deid_archive_stats_get;
    let _ = mailbox_service::ai::deid::deid_config_set;
    let _ = mailbox_service::ai::deid::deid_config_test;
    let _ = mailbox_service::ai::deid::deid_token_set;
    let _ = mailbox_service::ai::deid::deid_token_clear;
    let _ = mailbox_service::ai::triage::commands::ai_triage_config_get;
    let _ = mailbox_service::ai::triage::commands::ai_triage_config_set;
    let _ = mailbox_service::ai::triage::commands::ai_triage_status;
    let _ = mailbox_service::ai::triage::commands::ai_triage_run_now;
    let _ = mailbox_service::ai::triage::commands::ai_message_summary_get;
    let _ = mailbox_service::ai::triage::commands::ai_cleanup_candidates;
    let _ = mailbox_service::ai::triage::commands::ai_message_keep;
    let _ = mailbox_service::ai::triage::commands::ai_message_unkeep;
    let _ = mailbox_service::ai::jev::commands::jev_config_get;
    let _ = mailbox_service::ai::jev::commands::jev_config_set;
    let _ = mailbox_service::ai::jev::commands::jev_config_test;
    let _ = mailbox_service::ai::jev::commands::jev_status;
    let _ = mailbox_service::ai::jev::commands::jev_rank_now;
    let _ = mailbox_service::stats::mail_stats_heatmap;
    let _ = mailbox_service::stats::mail_stats_overview;
    let _ = mailbox_service::stats::mail_stats_day_senders;
    let _ = mailbox_service::stats::mail_stats_cancel;
    let _ = mailbox_service::unsubscribe::unsubscribe_scan;
    let _ = mailbox_service::unsubscribe::unsubscribe_scan_start;
    let _ = mailbox_service::unsubscribe::unsubscribe_scan_status;
    let _ = mailbox_service::unsubscribe::unsubscribe_scan_latest;
    let _ = mailbox_service::unsubscribe::unsubscribe_scan_cancel;
    let _ = mailbox_service::unsubscribe::unsubscribe_exclude_keywords_get;
    let _ = mailbox_service::unsubscribe::unsubscribe_exclude_keywords_set;
    let _ = mailbox_service::tempmail::tempmail_config_set;
    let _ = mailbox_service::tempmail::tempmail_config_status;
    let _ = mailbox_service::tempmail::temp_mail_global_inbox_set_enabled;
    let _ = mailbox_service::tempmail::temp_mail_global_inbox_page;
    let _ = mailbox_service::tempmail::temp_mail_global_inbox_detail;
    let _ = mailbox_service::tempmail::temp_mail_settings;
    let _ = mailbox_service::tempmail::temp_mail_create_address;
    let _ = mailbox_service::tempmail::temp_mail_address_list;
    let _ = mailbox_service::tempmail::temp_mail_address_search;
    let _ = mailbox_service::tempmail::temp_mail_adopt_address;
    let _ = mailbox_service::tempmail::temp_mail_fetch;
    let _ = mailbox_service::tempmail::temp_mail_message_detail;
    let _ = mailbox_service::tempmail::temp_mail_send;
    let _ = mailbox_service::tempmail::temp_mail_sendbox;
    let _ = mailbox_service::tempmail::temp_mail_pin_to_mailbox;
    let _ = mailbox_service::tempmail::temp_mail_pin_address;
    let _ = mailbox_service::tempmail::temp_mail_address_delete;
    let _ = mailbox_service::message::message_list_unified_inbox;
    let _ = mailbox_service::message::message_list_page;
    let _ = mailbox_service::message::message_list_folder;
    let _ = mailbox_service::message::message_list_thread;
    let _ = mailbox_service::message::message_move;
    let _ = mailbox_service::message::message_copy;
    let _ = mailbox_service::message::message_update_flags;
    let _ = mailbox_service::message::labels::message_label_catalog;
    let _ = mailbox_service::message::labels::message_label_match;
    let _ = mailbox_service::message::labels::message_label_rename;
    let _ = mailbox_service::message::message_labels_get;
    let _ = mailbox_service::message::message_batch;
    let _ = mailbox_service::message::messages_mark_all_read;
    let _ = mailbox_service::message::message_set_category;
    let _ = mailbox_service::message::message_snooze;
    let _ = mailbox_service::message::message_recall_capability;
    let _ = mailbox_service::message::message_recall;
    let _ = mailbox_service::message::compose_send;
    let _ = mailbox_service::message::compose_ack_send_receipt;
    let _ = mailbox_service::message::compose_outbox_list;
    let _ = mailbox_service::message::compose_outbox_resolve;
    let _ = mailbox_service::message::compose_outbox_reschedule;
    let _ = mailbox_service::message::compose_outbox_cancelled_draft;
    let _ = mailbox_service::message::compose_resume_draft;
    let _ = mailbox_service::message::compose_attachment::compose_attachment_begin;
    let _ = mailbox_service::message::compose_attachment::compose_attachment_write;
    let _ = mailbox_service::message::compose_attachment::compose_attachment_release;
    let _ = mailbox_service::message::compose_attachment::picker::compose_attachment_pick;
    let _ = mailbox_service::message::compose_attachment::picker::compose_attachment_cancel_pick;
    let _ = mailbox_service::message::compose_send_with_undo;
    let _ = mailbox_service::message::compose_save_draft;
    let _ = mailbox_service::tray::workspace_lifecycle_set;
    let _ = mailbox_service::message::compose_schedule;
    let _ = mailbox_service::message::compose_list_scheduled;
    let _ = mailbox_service::message::compose_cancel_scheduled;
    let _ = mailbox_service::message::compose_bulk_single_plan;
    let _ = mailbox_service::message::search_query;
    let _ = mailbox_service::notifications::notification_new_mail_toast_summary;
    let _ = mailbox_service::notifications::notification_new_mail_candidate;
    let _ = mailbox_service::notifications::notification_new_mail_decision;
    let _ = mailbox_service::notifications::notification_mark_delivered;
    let _ = mailbox_service::notifications::system_notification_show;
    let _ = mailbox_service::notifications::open::notification_take_open_target;
    let _ = mailbox_service::notifications::notification_preference_upsert;
    let _ = mailbox_service::notifications::notification_preference_list;
    let _ = mailbox_service::notifications::notification_preference_effective;
    let _ = mailbox_service::notifications::notification_preference_clear;
    let _ = mailbox_service::notifications::do_not_disturb_upsert;
    let _ = mailbox_service::notifications::do_not_disturb_get;
    let _ = mailbox_service::notifications::do_not_disturb_active;
    let _ = mailbox_service::contacts::contact_page;
    let _ = mailbox_service::contacts::contact_import_undo;
    let _ = mailbox_service::contacts::contact_list;
    let _ = mailbox_service::contacts::contact_upsert;
    let _ = mailbox_service::contacts::contact_delete;
    let _ = mailbox_service::contacts::contact_restore;
    let _ = mailbox_service::contacts::contact_add_sender_from_message;
    let _ = mailbox_service::contacts::recipient_autocomplete;
    let _ = mailbox_service::contacts::contact_group_list;
    let _ = mailbox_service::contacts::contact_group_upsert;
    let _ = mailbox_service::contacts::contact_group_delete;
    let _ = mailbox_service::contacts::contact_group_set_members;
    let _ = mailbox_service::contacts::contact_group_members;
    let _ = mailbox_service::contacts::contact_group_expand;
    let _ = mailbox_service::contacts::contact_enterprise_import;
    let _ = mailbox_service::contacts::contact_vcard_import;
    let _ = mailbox_service::contacts::contact_vcard_export;
    let _ = mailbox_service::calendar::calendar_event_upsert;
    let _ = mailbox_service::calendar::calendar_event_list;
    let _ = mailbox_service::calendar::calendar_event_delete;
    let _ = mailbox_service::calendar::calendar_reminders_due;
    let _ = mailbox_service::calendar::calendar_reminder_mark_triggered;
    let _ = mailbox_service::calendar::calendar_invite_preview;
    let _ = mailbox_service::calendar::calendar_invite_handle;
    let _ = mailbox_service::calendar::calendar_sync_state_upsert;
    let _ = mailbox_service::calendar::calendar_sync_state_get;
    let _ = mailbox_service::calendar::calendar_sync_operation_enqueue;
    let _ = mailbox_service::calendar::calendar_sync_operation_list;
    let _ = mailbox_service::calendar::calendar_sync_operation_mark_done;
    let _ = mailbox_service::calendar::calendar_sync_conflict_record;
    let _ = mailbox_service::calendar::calendar_sync_conflict_list;
    let _ = mailbox_service::calendar::calendar_sync_conflict_resolve;
    let _ = mailbox_service::task::task_upsert;
    let _ = mailbox_service::task::task_list;
    let _ = mailbox_service::task::task_complete;
    let _ = mailbox_service::task::task_reopen;
    let _ = mailbox_service::task::task_source;
    let _ = mailbox_service::task::task_from_message;
    let _ = mailbox_service::maintenance::storage_usage;
    let _ = mailbox_service::storage_archive::storage_health_check;
    let _ = mailbox_service::maintenance::storage_maintenance_run;
    let _ = mailbox_service::config_commands::storage_cache_config_get;
    let _ = mailbox_service::config_commands::storage_cache_config_set;
    let _ = mailbox_service::sync_commands::account_sync_now;
    let _ = mailbox_service::sync_commands::account_revalidate;
    let _ = mailbox_service::sync_commands::source::message_source;
    let _ = mailbox_service::sync_commands::message_get_body;
    let _ = mailbox_service::sync_commands::message_get_body_preview;
    let _ = mailbox_service::sync_commands::message_open_reader;
    let _ = mailbox_service::sync_commands::archive::message_find_remote_copy;
    let _ = mailbox_service::sync_commands::archive::message_restore_remote_copy;
    let _ = mailbox_service::sync_commands::message_cancel_body;
    let _ = mailbox_service::outbox_worker::outbox_replay_now;
    let _ = mailbox_service::tray::autostart_get;
    let _ = mailbox_service::tray::autostart_status;
    let _ = mailbox_service::tray::autostart_set;

    let manifest = mailbox_service::system::app_bridge_manifest();
    assert_eq!(manifest.commands.len(), 261);
    assert!(manifest.events.contains(&"ai://triage_status"));
}

#[derive(Default)]
struct EventCounter(AtomicUsize);
impl HostCallbacks for EventCounter {
    fn on_event(&self, event: &AppEvent) {
        if matches!(event, AppEvent::NotificationOpenPending) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[test]
fn host_broadcast_and_callback_deliver_the_same_event() {
    let callbacks = Arc::new(EventCounter::default());
    let host = AppHost::new(
        mailbox_service::platform::runtime_handle(),
        callbacks.clone(),
    );
    let mut receiver = host.subscribe();
    host.clone().emit(AppEvent::NotificationOpenPending);
    assert!(matches!(
        receiver.try_recv(),
        Ok(AppEvent::NotificationOpenPending)
    ));
    assert_eq!(callbacks.0.load(Ordering::Relaxed), 1);
}

#[test]
fn synchronous_host_runs_async_and_blocking_tasks() {
    block_on(async {
        assert_eq!(spawn(async { 6 }).await.unwrap(), 6);
        assert_eq!(spawn_blocking(|| 7).await.unwrap(), 7);
    });
}
