//! 原生客户端基础契约。

use mailbox_gpui::{
    actions::{Command, KeyContext, SHORTCUTS},
    html_view::{Block, ImageSource, Link, parse_html, parse_plain_text, safe_preview},
    i18n::{I18n, Locale, keys},
    theme::{ListDensity, MailboxTheme, ThemeMode, ThemePalette, contrast},
};

#[test]
fn executable_content_and_unsafe_links_are_removed() {
    let doc = parse_html(
        r#"<script>script-marker</script><style>style-marker</style>
        <form action="https://evil.example"><p>form-marker</p></form>
        <iframe>frame-marker</iframe><object>object-marker</object>
        <base href="https://evil.example"><meta http-equiv="refresh" content="0">
        <p onclick="event-marker"><a href="jav&#97;script:alert(1)">safe text</a>
        <a href="data:text/html,evil">safe too</a></p>"#,
    );
    let printed = format!("{doc:?}");
    assert!(printed.contains("safe text"));
    assert!(!printed.contains("-marker"));
    assert!(!printed.contains("External"));
    assert!(!printed.contains("alert(1)"));
}

#[test]
fn images_and_links_carry_typed_destinations() {
    let doc = parse_html(
        r#"<img src="cid:abc@local"><img src="https://example.org/pixel" alt="pixel">
        <img src="//another.example/pixel"><img src="data:image/svg+xml;base64,AAAA">
        <a href="https://example.org/help">help</a>
        <a href="mailto:to@example.org?cc=cc%40example.org&amp;bcc=blind%40example.org&amp;subject=Hello+there&amp;body=A%0AB">mail</a>"#,
    );
    assert_eq!(doc.blocked_remote_images(), 2);
    assert!(
        matches!(&doc.blocks()[0], Block::Image { source: ImageSource::Cid(id), .. } if id == "abc@local")
    );
    assert!(
        matches!(&doc.blocks()[1], Block::Image { source: ImageSource::Remote(url), .. } if url.host_str() == Some("example.org"))
    );
    let links = doc.links().collect::<Vec<_>>();
    assert!(matches!(links[0], Link::External(url) if url.host_str() == Some("example.org")));
    assert!(
        matches!(links[1], Link::Mailto(mail) if mail.to == ["to@example.org"] &&
        mail.cc == ["cc@example.org"] && mail.bcc == ["blind@example.org"] &&
        mail.subject == "Hello there" && mail.body == "A\nB")
    );
}

#[test]
fn remote_images_in_tables_remain_blocked_and_counted() {
    let doc = parse_html(
        r#"<table><tr><td><img src="https://example.org/pixel" alt="chart"></td></tr></table>"#,
    );
    assert_eq!(doc.blocked_remote_images(), 1);
    assert!(doc.links().next().is_none());
    assert!(
        matches!(doc.blocks(), [Block::Image { source: ImageSource::Remote(_), alt }] if alt == "chart")
    );
}

#[test]
fn table_is_bounded_and_history_has_collapsible_quotes() {
    let table = format!(
        "<table>{}</table>",
        format!("<tr>{}</tr>", "<td>Cell</td>".repeat(16)).repeat(68)
    );
    let doc = parse_html(&format!(
        r#"{table}<div class="gmail_quote"><blockquote>Old</blockquote></div><div id="divRplyFwdMsg">From</div><p>Reply thread</p>"#
    ));
    assert!(doc.has_complex_layout());
    assert!(
        matches!(&doc.blocks()[0], Block::Table { rows, truncated: true } if rows.len() <= 64 && rows.iter().all(|row| row.len() <= 12))
    );
    assert!(matches!(
        &doc.blocks()[1],
        Block::Quote { folded: true, .. }
    ));
    assert!(matches!(
        &doc.blocks()[2],
        Block::Quote { folded: true, .. }
    ));
    let plain = parse_plain_text("Hello https://example.org.\n\n> Old\n>> Older");
    assert_eq!(plain.links().count(), 1);
    assert!(matches!(
        plain.blocks().last().unwrap(),
        Block::Quote { folded: true, .. }
    ));
}

#[test]
fn preview_blocks_network_and_is_removed_on_cleanup() {
    let path = safe_preview::export_safe_browser_preview(
        r#"<script>alert(1)</script><p style="background:url(https://unused.example)"><img src="//tracker.example/a"><a href="https://tracker.example/b">B</a><form><input></form></p>"#,
        "<unsafe>&",
    ).unwrap();
    let preview = std::fs::read_to_string(&path).unwrap();
    assert!(preview.contains("default-src 'none'; img-src data:; style-src 'unsafe-inline';"));
    assert!(preview.contains("&lt;unsafe&gt;&amp;"));
    for forbidden in ["<script", "<form", "tracker.example", "unused.example"] {
        assert!(!preview.contains(forbidden));
    }
    safe_preview::cleanup_safe_previews().unwrap();
    assert!(!path.exists());
}

#[test]
fn four_palettes_and_six_importance_levels_keep_text_readable() {
    for (palette, mode, background) in [
        (ThemePalette::SandGraphite, ThemeMode::Light, 0x00f0_ece6),
        (ThemePalette::SandGraphite, ThemeMode::Dark, 0x0000_0000),
        (ThemePalette::Anthropic, ThemeMode::Light, 0x00f6_f2ea),
        (ThemePalette::Anthropic, ThemeMode::Dark, 0x0015_1312),
    ] {
        let theme = MailboxTheme::resolve(palette, mode, ListDensity::Standard, false);
        assert_eq!(theme.background, background);
        assert!(contrast(theme.primary, theme.primary_foreground) >= 4.5);
        assert!(contrast(theme.muted, theme.surface) >= 4.5);
        assert!(contrast(theme.sidebar_muted, theme.sidebar) >= 4.5);
        assert!(contrast(theme.accent, theme.accent_foreground) >= 4.5);
        for score in 0..6 {
            let (stripe, fill) = theme.importance(score).unwrap();
            assert!(contrast(theme.foreground, fill) >= 4.5);
            assert!(contrast(stripe, fill) >= 1.7);
        }
    }
    assert!(
        MailboxTheme::resolve(
            ThemePalette::SandGraphite,
            ThemeMode::System,
            ListDensity::Compact,
            true
        )
        .dark
    );
    let dark = MailboxTheme::resolve(
        ThemePalette::Anthropic,
        ThemeMode::Dark,
        ListDensity::Standard,
        false,
    );
    assert!((dark.selection_bg.opacity - 0.42).abs() < f32::EPSILON);
    assert_eq!(dark.selection_bg.rgb, dark.accent);
    assert!((dark.component_colors().scrollbar_thumb_hover.a - 0.52).abs() < f32::EPSILON);
}

#[test]
fn dictionaries_have_same_coverage_and_localize_formats() {
    let zh = I18n::new(Locale::ZhCn);
    let en = I18n::new(Locale::EnUs);
    assert!(keys().len() > 400);
    for key in keys() {
        assert!(!zh.get(key).unwrap().is_empty(), "{key}");
        let en_text = en.get(key).unwrap();
        assert!(!en_text.is_empty(), "{key}");
        assert!(
            !en_text
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "{key}: {en_text}"
        );
    }
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
    assert_eq!(zh.date(day), "2026年12月3日");
    assert_eq!(en.date(day), "Dec 3, 2026");
    assert_eq!(en.unread(1000), "999+");
    let time = chrono::NaiveTime::from_hms_opt(7, 5, 0).unwrap();
    let same_year = chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
    let previous_year = chrono::NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
    assert_eq!(zh.short_mail_date(day, time, day), "07:05");
    assert_eq!(en.short_mail_date(day, time, day), "07:05");
    assert_eq!(zh.short_mail_date(same_year, time, day), "1月2日");
    assert_eq!(en.short_mail_date(same_year, time, day), "Jan 2");
    assert_eq!(zh.short_mail_date(previous_year, time, day), "2025/12/31");
    assert_eq!(en.short_mail_date(previous_year, time, day), "2025/12/31");
}

#[test]
fn only_bounded_static_raster_data_is_retained() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/Z9sAAAAASUVORK5CYII=";
    let doc = parse_html(&format!(
        r#"<img src="data:image/png;base64,{png}"><img src="data:image/png;base64,{}"><img src="data:image/gif;base64,AAAA"><img src="data:image/svg+xml;base64,AAAA">"#,
        "A".repeat(350_000),
    ));
    assert!(matches!(
        &doc.blocks()[0],
        Block::Image {
            source: ImageSource::DataUri(_),
            ..
        }
    ));
    assert!(doc.blocks()[1..].iter().all(|block| matches!(
        block,
        Block::Image {
            source: ImageSource::Unavailable,
            ..
        }
    )));
}

#[test]
fn larger_embedded_png_renders_within_the_inline_budget() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };

    let png = |height| {
        let mut png = Vec::new();
        PngEncoder::new_with_quality(
            &mut png,
            CompressionType::Uncompressed,
            FilterType::NoFilter,
        )
        .write_image(
            &vec![128; 512 * usize::try_from(height).unwrap() * 3],
            512,
            height,
            ExtendedColorType::Rgb8,
        )
        .unwrap();
        png
    };
    let doc = |png| {
        parse_html(&format!(
            r#"<img src="data:image/png;base64,{}">"#,
            STANDARD.encode(png)
        ))
    };
    let large = png(256);
    assert!((385_298..=512 * 1024).contains(&large.len()));
    let doc_large = doc(large);
    let doc_oversized = doc(png(384));
    assert!(matches!(
        &doc_large.blocks()[0],
        Block::Image {
            source: ImageSource::DataUri(_),
            ..
        }
    ));
    assert!(matches!(
        &doc_oversized.blocks()[0],
        Block::Image {
            source: ImageSource::Unavailable,
            ..
        }
    ));
}

#[test]
fn deep_markup_and_large_input_respect_native_budgets() {
    let deep = format!(
        "{}unsafe depth{}<p>after</p>",
        "<div>".repeat(80),
        "</div>".repeat(80)
    );
    let doc = parse_html(&deep);
    assert!(doc.truncated());
    assert!(!format!("{doc:?}").contains("unsafe depth"));
    assert!(format!("{doc:?}").contains("after"));
    assert!(parse_html(&"<br>".repeat(13_000)).truncated());
    assert!(parse_plain_text(&"邮箱".repeat(1_000_000)).truncated());
}

#[test]
fn directory_has_typed_actions_and_single_keys_are_scoped() {
    let mut names = std::collections::HashSet::new();
    for entry in SHORTCUTS {
        let action = entry.command.action();
        assert!(names.insert(action.name()), "重复动作 {}", action.name());
        assert!(I18n::new(Locale::EnUs).get(entry.label_key).is_some());
        if entry.keys.iter().any(|key| key.len() == 1) {
            assert_eq!(entry.context, KeyContext::Workspace);
        }
    }
    assert_eq!(names.len(), 23);
    assert!(SHORTCUTS.iter().any(|entry| {
        entry.command == Command::FindInMessage
            && entry.context == KeyContext::Shell
            && entry.keys == ["ctrl-f"]
    }));
}
