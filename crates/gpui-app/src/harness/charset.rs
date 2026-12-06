use super::{Result, folder_id, message_id};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use mailbox_core::{Account, EmailAddress, MessageEnvelope};
use mailbox_service::ui_harness::{BlobStore, MailboxStore};
use std::io::Cursor;
use uuid::Uuid;

pub(in crate::harness) const CHARSET_MAIL: Uuid = message_id(1, 0);

pub(super) fn seed(
    store: &MailboxStore,
    blobs: &BlobStore,
    account: &Account,
    refetch: bool,
) -> Result<()> {
    let envelope = MessageEnvelope {
        id: CHARSET_MAIL,
        account_id: account.id,
        folder_id: folder_id(1, 0),
        from: EmailAddress {
            address: "staff@mountain.invalid".into(),
            display_name: Some("山岚设计 · 员工服务".into()),
        },
        subject: "员工满意度调查邀请".into(),
        snippet: "[cid:survey.png@fixture] ��������".into(),
        has_attachment: !refetch,
        date_epoch: Some(1_767_269_401),
        seen: false,
        flagged: false,
        pinned: false,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_message_envelope(&envelope)?;
    store.set_ews_item_id(CHARSET_MAIL, "charset-harness-fixture")?;
    let bytes = if refetch {
        "Content-Type: text/html; charset=utf-8\r\n\r\n\
         <p>员工满意度调查邀请</p><p>Mountain Design | Staff Services</p>\
         <p>��������</p>"
            .as_bytes()
            .to_vec()
    } else {
        mime()?
    };
    let body_ref = blobs.put_message_body(CHARSET_MAIL, &bytes)?;
    store.set_message_body_ref(CHARSET_MAIL, &body_ref)?;
    Ok(())
}

fn mime() -> Result<Vec<u8>> {
    let mut raw = b"MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=fixture\r\n\r\n\
        --fixture\r\nContent-Type: text/html\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n\
        <html><head><meta charset=3Dgb2312></head><body>\r\n\
        <div style=3D'position:relative'>\r\n\
        <img src=3D'cid:survey.png@fixture' alt=3D'[image:survey.png]'\r\n \
        style=3D'float:left;position:absolute;width:1200px;height:1600px'>\r\n\
        <p>=D4=B1=B9=A4=C2=FA=D2=E2=B6=C8=B5=F7=B2=E9=D1=FB=C7=EB</p>\r\n\
        <p>=D6=D0=CE=C4=D2=B3=BD=C5</p>\r\n\
        <p>Mountain Design | Staff Services</p></div></body></html>\r\n\
        --fixture\r\nContent-Type: image/png\r\nContent-Disposition: inline; filename=survey.png\r\n\
        Content-ID: <survey.png@fixture>\r\nContent-Transfer-Encoding: binary\r\n\r\n"
        .to_vec();
    let poster = RgbImage::from_fn(1200, 1600, |x, y| {
        let color = match (x, y) {
            (65..=250, 65..=160) | (110..=1090, 340..=450) => [38, 98, 89],
            (110..=1090, 525..=630 | 705..=810 | 885..=990) => [223, 231, 213],
            (110..=315, 1170..=1375) if ((x + y) / 19).is_multiple_of(2) => [38, 98, 89],
            (760..=1090, 1170..=1490) => [198, 217, 199],
            _ => [249, 248, 234],
        };
        Rgb(color)
    });
    let mut encoded = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(poster).write_to(&mut encoded, ImageFormat::Png)?;
    raw.extend(encoded.into_inner());
    raw.extend_from_slice(
        b"\r\n--fixture\r\nContent-Type: application/pdf\r\n\
        Content-Disposition: attachment; filename=survey-guide.pdf\r\n\r\n%PDF-1.4\r\n",
    );
    raw.resize(raw.len() + 12_288, b' ');
    raw.extend_from_slice(b"\r\n--fixture--\r\n");
    Ok(raw)
}
