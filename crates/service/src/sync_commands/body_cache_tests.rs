use super::{
    MessageBodyDto,
    body_cache::{BodyContentKey, RenderedBodyCache},
};
use std::{cell::Cell, path::PathBuf};
use uuid::Uuid;

fn fixture_body(id: Uuid, text: String) -> MessageBodyDto {
    MessageBodyDto {
        message_id: id.to_string(),
        text,
        html: None,
        html_synthesized: false,
        downloaded: false,
        charset_repair_failure: None,
        attachments: Vec::new(),
        reply_headers: None,
    }
}

#[test]
fn same_generation_reuses_local_render_but_lock_epoch_drops_it() {
    let cache = RenderedBodyCache::new();
    let epoch = cache.epoch();
    let id = Uuid::new_v4();
    let key = BodyContentKey::from_bytes(PathBuf::from("fixture"), id, "body.emlpart", b"one");
    let changed = BodyContentKey::from_bytes(PathBuf::from("fixture"), id, "body.emlpart", b"two");
    let parse_count = Cell::new(0);
    let render = |text: &str| {
        parse_count.set(parse_count.get() + 1);
        MessageBodyDto {
            message_id: id.to_string(),
            text: text.into(),
            html: None,
            html_synthesized: false,
            downloaded: false,
            charset_repair_failure: None,
            attachments: Vec::new(),
            reply_headers: None,
        }
    };
    for _ in 0..3 {
        assert_eq!(
            cache
                .resolve(epoch, &key, || Some((render("one"), 3, true)))
                .unwrap()
                .unwrap()
                .body
                .text,
            "one"
        );
    }
    assert_eq!(parse_count.get(), 1);
    assert_eq!(
        cache
            .resolve(epoch, &changed, || Some((render("two"), 3, true)))
            .unwrap()
            .unwrap()
            .body
            .text,
        "two"
    );
    assert_eq!(parse_count.get(), 2);

    cache.clear();
    assert!(
        cache
            .resolve(epoch, &key, || panic!("retired read must not repopulate"))
            .is_err()
    );
    cache
        .resolve(cache.epoch(), &key, || Some((render("one"), 3, true)))
        .unwrap();
    assert_eq!(parse_count.get(), 3);
}

#[test]
fn load_finishing_after_lock_cannot_repopulate_or_return_previous_body() {
    let cache = RenderedBodyCache::new();
    let epoch = cache.epoch();
    let id = Uuid::new_v4();
    let old = BodyContentKey::from_bytes(PathBuf::from("fixture"), id, "body.emlpart", b"abc");
    let (started, received) = std::sync::mpsc::channel();
    let (finish, resume) = std::sync::mpsc::channel();
    let shared = &cache;
    std::thread::scope(|scope| {
        let key = old.clone();
        let worker = scope.spawn(move || {
            shared.resolve(epoch, &key, || {
                started.send(()).unwrap();
                resume.recv().unwrap();
                Some((fixture_body(id, "old".to_owned()), 3, true))
            })
        });
        received.recv().unwrap();
        shared.clear();
        finish.send(()).unwrap();
        assert!(worker.join().unwrap().is_err());
    });
    let body = cache
        .resolve(cache.epoch(), &old, || {
            Some((fixture_body(id, "new".to_owned()), 3, true))
        })
        .unwrap()
        .unwrap();
    assert_eq!(body.body.text, "new");
}

#[test]
fn oversized_render_is_returned_without_retaining_its_allocation() {
    let cache = RenderedBodyCache::new();
    let id = Uuid::new_v4();
    let key = BodyContentKey::from_bytes(PathBuf::from("fixture"), id, "body.emlpart", b"large");
    let loads = Cell::new(0);
    for attempt in 1..=2 {
        let body = cache
            .resolve(cache.epoch(), &key, || {
                loads.set(loads.get() + 1);
                Some((fixture_body(id, "a".repeat(9 * 1024 * 1024)), 5, true))
            })
            .unwrap()
            .unwrap();
        assert_eq!(body.body.text.len(), 9 * 1024 * 1024);
        assert_eq!(loads.get(), attempt);
    }
}

#[test]
fn concurrent_requests_share_rendering_for_the_same_generation() {
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    let cache = RenderedBodyCache::new();
    let id = Uuid::new_v4();
    let key = BodyContentKey::from_bytes(PathBuf::from("fixture"), id, "body.emlpart", b"same");
    let factory_calls = AtomicUsize::new(0);
    let barrier = Barrier::new(6);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    cache
                        .resolve(cache.epoch(), &key, || {
                            factory_calls.fetch_add(1, Ordering::Relaxed);
                            std::thread::yield_now();
                            Some((fixture_body(id, "same".into()), 4, true))
                        })
                        .unwrap()
                        .unwrap()
                })
            })
            .collect();
        let results: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert!(
            results
                .iter()
                .all(|body| std::sync::Arc::ptr_eq(body, &results[0]))
        );
    });
    assert_eq!(factory_calls.load(Ordering::Relaxed), 1);
}
