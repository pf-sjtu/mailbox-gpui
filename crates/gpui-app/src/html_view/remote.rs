//! 已经明确授权的远图加载，和普通正文解析保持独立。

use super::{
    Block, ImageSource, SafeDocument,
    source::{MAX_IMAGE_BYTES, raster_image},
};
use gpui_kit::Image;
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use url::Url;

const LIMIT: usize = 12;

pub(crate) fn urls(document: &SafeDocument) -> Vec<Url> {
    fn visit(blocks: &[Block], found: &mut Vec<Url>, seen: &mut HashSet<Url>) {
        for block in blocks {
            if found.len() >= LIMIT {
                return;
            }
            match block {
                Block::Image {
                    source: ImageSource::Remote(url),
                    ..
                } if seen.insert(url.clone()) => found.push(url.clone()),
                Block::Quote { blocks, .. } => visit(blocks, found, seen),
                Block::List { items, .. } => {
                    for blocks in items {
                        visit(blocks, found, seen);
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    visit(document.blocks(), &mut found, &mut HashSet::new());
    found
}

pub(crate) async fn fetch(
    urls: Vec<Url>,
    lock_epoch: Arc<AtomicU64>,
    epoch: u64,
) -> Result<HashMap<Url, Arc<Image>>, String> {
    mailbox_service::network_policy::require_network_access().map_err(|error| error.to_string())?;
    let mut images = HashMap::new();
    for url in urls {
        if lock_epoch.load(Ordering::Acquire) != epoch {
            break;
        }
        let response =
            tokio::time::timeout(Duration::from_secs(4), load(&url, &lock_epoch, epoch)).await;
        if let Ok(Some(image)) = response {
            images.insert(url, image);
        }
    }
    Ok(images)
}

#[cfg(all(test, feature = "ui-harness"))]
#[tokio::test]
async fn capture_rejects_remote_images_before_dns() {
    let url = Url::parse("https://127.0.0.1/pixel.png").unwrap();
    let result = fetch(vec![url], Arc::new(AtomicU64::new(0)), 0).await;
    assert!(
        result
            .err()
            .unwrap()
            .contains("UI_HARNESS_NETWORK_DISABLED")
    );
}

async fn load(url: &Url, lock_epoch: &AtomicU64, epoch: u64) -> Option<Arc<Image>> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
    {
        return None;
    }
    let host = url.host_str()?;
    // 将已验证的地址绑定到这次 HTTPS 连接，避免 DNS 二次解析。
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.trim_matches(['[', ']']), 443))
        .await
        .ok()?
        .filter(|address| public(address.ip()))
        .take(8)
        .collect();
    if addresses.is_empty() || lock_epoch.load(Ordering::Acquire) != epoch {
        return None;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .timeout(Duration::from_secs(4))
        .build()
        .ok()?;
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|len| len > MAX_IMAGE_BYTES as u64)
    {
        return None;
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    if !matches!(content_type.as_str(), "image/png" | "image/jpeg") {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if lock_epoch.load(Ordering::Acquire) != epoch
            || bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES
        {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let image = raster_image(&content_type, bytes, MAX_IMAGE_BYTES)?;
    Some(Arc::new(Image::from_bytes(
        image.format,
        image.bytes.to_vec(),
    )))
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x01ff | 0x0db8) | (0x2002 | 0x3fff, _)
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{public, urls};
    #[test]
    fn authorized_remote_targets_exclude_special_addresses() {
        for ip in [
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "10.4.3.2",
            "::1",
            "::ffff:127.0.0.1",
            "2001:db8::1",
            "2002:7f00:1::",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(public("2606:4700::1111".parse().unwrap()));
    }

    #[test]
    fn consent_covers_unique_images_in_the_active_document() {
        let doc = super::super::parse_html(
            r#"<img src="https://a.example/x"><blockquote><img src="https://a.example/x"><img src="https://b.example/y"></blockquote>"#,
        );
        assert_eq!(doc.blocked_remote_images(), 3);
        assert_eq!(urls(&doc).len(), 2);
    }
}
