//! Live search against ~/.config/mailbox/mailbox.sqlite
use mailbox_core::AppPaths;
use mailbox_storage::MailboxStore;

fn main() {
    let paths = AppPaths::default_paths().expect("paths");
    let store = MailboxStore::open_app_database(&paths).expect("db");
    let healed = store
        .reindex_missing_search_from_envelopes(500)
        .expect("reindex");
    println!("reindexed_missing={healed}");
    for q in ["下周", "邮件", "发票", "广发"] {
        let hits = store.search_message_results(q, 10, 0).expect("search");
        println!("q={q:?} count={}", hits.len());
        for h in hits.iter().take(3) {
            println!(
                "  - {}",
                h.envelope.subject.chars().take(50).collect::<String>()
            );
        }
    }
}
