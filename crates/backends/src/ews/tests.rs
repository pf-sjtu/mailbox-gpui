use super::*;

#[test]
fn builds_and_parses_create_item_send() {
    let xml = build_create_item_send_request("Exchange2013_SP1", b"From: a@b\r\n\r\nhello");
    assert!(xml.contains("CreateItem MessageDisposition=\"SendAndSaveCopy\""));
    assert!(xml.contains("DistinguishedFolderId Id=\"sentitems\""));
    assert!(xml.contains("MimeContent CharacterSet=\"UTF-8\""));
    assert!(xml.contains(&BASE64.encode(b"From: a@b\r\n\r\nhello")));

    parse_create_item_send_response(
        r#"<m:CreateItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode></m:CreateItemResponseMessage>"#,
    )
    .expect("success response");

    let err = parse_create_item_send_response(
        r#"<m:CreateItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorSendAsDenied</m:ResponseCode><m:MessageText>not allowed</m:MessageText></m:CreateItemResponseMessage>"#,
    )
    .expect_err("error response");
    assert!(err.to_string().contains("not allowed"), "{err}");
}

#[test]
fn builds_find_item_soap() {
    let xml = build_find_item_request("Exchange2013_SP1", "inbox", 50, 40);
    assert!(xml.contains(r#"FieldURI="item:Preview""#));
    assert!(xml.contains("<m:FindItem Traversal=\"Shallow\">"));
    assert!(xml.contains("<t:DistinguishedFolderId Id=\"inbox\"/>"));
    assert!(xml.contains("MaxEntriesReturned=\"50\""));
    assert!(xml.contains("Offset=\"40\""));
    assert!(xml.contains("BasePoint=\"Beginning\""));
    assert!(xml.contains("DateTimeReceived"));
    assert!(xml.contains("RequestServerVersion Version=\"Exchange2013_SP1\""));
}

#[test]
fn parses_only_message_level_preview_and_preserves_entities() {
    let xml = r#"<m:Items>
        <t:Message><t:ItemId Id="with-preview"/><t:Preview>甲 &amp; 乙 &#x1F4E7; <![CDATA[<原文>]]></t:Preview>
          <t:Attachments><t:Preview>ignore this</t:Preview></t:Attachments>
        </t:Message>
        <t:Message><t:ItemId Id="empty"/><t:Preview/></t:Message>
        <t:Message><t:ItemId Id="missing"/></t:Message>
    </m:Items>"#;
    let items = parse_items_response(xml).unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].preview.as_deref(), Some("甲 & 乙 📧 <原文>"));
    assert_eq!(items[1].preview, None);
    assert_eq!(items[2].preview, None);
}

#[test]
fn builds_and_parses_get_item_identity_with_namespaces() {
    let request = build_get_item_identity_request("Exchange2013_SP1", "AAMk&1");
    assert!(request.contains("<t:BaseShape>IdOnly</t:BaseShape>"));
    assert!(request.contains("FieldURI=\"item:ParentFolderId\""));
    assert!(request.contains("Id=\"AAMk&amp;1\""));
    let identity = parse_get_item_identity_response(
        r#"<s:Envelope><s:Body><m:GetItemResponse><m:ResponseMessages><m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Message><t:ItemId Id="item-1" ChangeKey="ck-2"/><t:ParentFolderId Id="folder-3"/></t:Message></m:Items></m:GetItemResponseMessage></m:ResponseMessages></m:GetItemResponse></s:Body></s:Envelope>"#,
    ).expect("identity parses");
    assert_eq!(
        identity,
        EwsItemIdentity {
            item_id: "item-1".to_owned(),
            change_key: "ck-2".to_owned(),
            parent_folder_id: "folder-3".to_owned()
        }
    );
}

#[test]
fn get_item_identity_maps_item_not_found_to_stable_error() {
    let error = parse_get_item_identity_response(
        r#"<m:GetItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetItemResponseMessage>"#,
    ).expect_err("not found is not a successful identity");
    assert!(error.to_string().contains("EWS_ITEM_NOT_FOUND"));
}

#[test]
fn builds_find_folder_and_parses_mail_folders() {
    let req = build_find_folder_request("Exchange2013_SP1");
    assert!(req.contains("FindFolder Traversal=\"Deep\""));
    assert!(req.contains("msgfolderroot"));
    let xml = r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"
  xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types"
  xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages">
  <s:Body>
<m:FindFolderResponse>
  <m:ResponseMessages>
    <m:FindFolderResponseMessage>
      <m:RootFolder>
        <t:Folders>
          <t:Folder>
            <t:FolderId Id="AAA_INBOX" ChangeKey="CK1"/>
            <t:DisplayName>收件箱</t:DisplayName>
            <t:FolderClass>IPF.Note</t:FolderClass>
            <t:TotalCount>10</t:TotalCount>
          </t:Folder>
          <t:Folder>
            <t:FolderId Id="AAA_PROJ" ChangeKey="CK2"/>
            <t:DisplayName>项目周报</t:DisplayName>
            <t:FolderClass>IPF.Note</t:FolderClass>
          </t:Folder>
          <t:CalendarFolder>
            <t:FolderId Id="AAA_CAL" ChangeKey="CK3"/>
            <t:DisplayName>日历</t:DisplayName>
          </t:CalendarFolder>
        </t:Folders>
      </m:RootFolder>
    </m:FindFolderResponseMessage>
  </m:ResponseMessages>
</m:FindFolderResponse>
  </s:Body>
</s:Envelope>"#;
    let folders = parse_find_folder_response(xml).unwrap();
    assert_eq!(folders.len(), 2);
    assert_eq!(folders[0].display_name, "收件箱");
    assert_eq!(folders[0].special_use.as_deref(), Some("inbox"));
    assert_eq!(folders[1].display_name, "项目周报");
    assert_eq!(folders[1].path, "ews:AAA_PROJ");
}

#[test]
fn builds_find_item_by_folder_id() {
    let xml = build_find_item_by_folder_id_request("Exchange2013_SP1", "AAMk&1", 20, 80);
    assert!(xml.contains("<t:FolderId Id=\"AAMk&amp;1\"/>"));
    assert!(xml.contains("Offset=\"80\""));
    assert!(!xml.contains("DistinguishedFolderId"));
}

#[test]
fn builds_move_folder_to_root_and_parent() {
    let root = build_move_folder_request("Exchange2013_SP1", "FID1", None);
    assert!(root.contains("<m:MoveFolder>"));
    assert!(root.contains("msgfolderroot"));
    assert!(root.contains("<t:FolderId Id=\"FID1\"/>"));

    let parent =
        build_move_folder_request("Exchange2013_SP1", "FID1", Some(("folder", "PARENT&1")));
    assert!(parent.contains("<t:FolderId Id=\"PARENT&amp;1\"/>"));
    assert!(parent.contains("ToFolderId"));
}

#[test]
fn splits_ntlm_domain_user() {
    assert_eq!(
        split_ntlm_identity(r"DOMAIN\exampleuser"),
        ("DOMAIN".to_owned(), "exampleuser".to_owned())
    );
    assert_eq!(
        split_ntlm_identity("exampleuser@example.com"),
        ("example.com".to_owned(), "exampleuser".to_owned())
    );
    assert_eq!(
        split_ntlm_identity("exampleuser"),
        (String::new(), "exampleuser".to_owned())
    );
}

#[test]
fn extracts_ntlm_challenge_from_www_authenticate() {
    let h = HeaderValue::from_static("NTLM TlRMTVNTUAACAAAA");
    assert_eq!(
        extract_ntlm_challenge(std::iter::once(&h)).as_deref(),
        Some("TlRMTVNTUAACAAAA")
    );
    let multi = HeaderValue::from_static("Negotiate, NTLM TlRMTVNTUAACAAAA");
    assert_eq!(
        extract_ntlm_challenge(std::iter::once(&multi)).as_deref(),
        Some("TlRMTVNTUAACAAAA")
    );
}

#[test]
fn builds_mark_read_soap_escapes_ids() {
    let xml = build_mark_read_request("Exchange2013_SP1", "id&1", "ck<2", true);
    assert!(xml.contains("Id=\"id&amp;1\""));
    assert!(xml.contains("ChangeKey=\"ck&lt;2\""));
    assert!(xml.contains("<t:IsRead>true</t:IsRead>"));
    let no_ck = build_mark_read_request("Exchange2013_SP1", "AAMk1", "", false);
    assert!(no_ck.contains("ConflictResolution=\"AlwaysOverwrite\""));
    assert!(!no_ck.contains("ChangeKey="));
    let flagged =
        build_update_item_flags_request("Exchange2013_SP1", "AAMk1", "", Some(true), Some(true));
    assert!(flagged.contains("FlagStatus>Flagged"));
    let moved =
        build_move_item_request("Exchange2013_SP1", "AAMk&1", "ck1", Some("junkemail"), None);
    assert!(moved.contains("MoveItem"));
    assert!(moved.contains("DistinguishedFolderId Id=\"junkemail\""));
    assert!(moved.contains("Id=\"AAMk&amp;1\""));
    let parsed = parse_move_item_response(
        r#"<m:MoveItemResponseMessage ResponseClass="Success"><m:Items>
        <t:Message><t:ItemId Id="NEW-ID" ChangeKey="CK"/></t:Message></m:Items></m:MoveItemResponseMessage>"#,
    )
    .expect("parse move");
    assert_eq!(parsed, "NEW-ID");
    let copied = build_copy_item_request("Exchange2013_SP1", "AAMk&1", "ck1", Some("drafts"), None);
    assert!(copied.contains("CopyItem"));
    assert!(copied.contains("DistinguishedFolderId Id=\"drafts\""));
    assert!(!copied.contains("MoveItem"));
    let parsed_copy = parse_copy_item_response(
        r#"<m:CopyItemResponseMessage ResponseClass="Success"><m:Items>
        <t:Message><t:ItemId Id="COPY-ID" ChangeKey="CK"/></t:Message></m:Items></m:CopyItemResponseMessage>"#,
    )
    .expect("parse copy");
    assert_eq!(parsed_copy, "COPY-ID");
    let deleted = build_delete_item_request("Exchange2013_SP1", "AAMk&1", "ck1");
    assert!(deleted.contains("DeleteItem"));
    assert!(deleted.contains("DeleteType=\"HardDelete\""));
    assert!(deleted.contains("Id=\"AAMk&amp;1\""));
    parse_delete_item_response(r#"<m:DeleteItemResponseMessage ResponseClass="Success"/>"#)
        .expect("parse delete success");
    parse_delete_item_response(
        r#"<m:DeleteItemResponseMessage ResponseClass="Error"><m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:DeleteItemResponseMessage>"#,
    )
    .expect("missing item is ok");
    let saved = build_create_item_save_draft_request(
        "Exchange2013_SP1",
        b"From: a@b\r\n\r\nbody",
        Some("drafts"),
        None,
    );
    assert!(saved.contains("CreateItem MessageDisposition=\"SaveOnly\""));
    assert!(saved.contains("DistinguishedFolderId Id=\"drafts\""));
    assert!(!saved.contains("SendAndSaveCopy"));
    let parsed_save = parse_create_item_save_draft_response(
        r#"<m:CreateItemResponseMessage ResponseClass="Success"><m:Items>
        <t:Message><t:ItemId Id="DRAFT-ID" ChangeKey="CK"/></t:Message></m:Items></m:CreateItemResponseMessage>"#,
    )
    .expect("parse save draft");
    assert_eq!(parsed_save, "DRAFT-ID");
}

#[test]
fn builds_get_item_request_with_best_body() {
    let xml = build_get_item_request("Exchange2013_SP1", "AAMk&1");
    assert!(xml.contains("<m:GetItem>"));
    assert!(xml.contains("<t:BodyType>Best</t:BodyType>"));
    assert!(xml.contains("Id=\"AAMk&amp;1\""));
    let id_only = build_get_item_id_only_request("Exchange2013_SP1", "AAMk&1");
    assert!(id_only.contains("<t:BaseShape>IdOnly</t:BaseShape>"));
    assert!(!id_only.contains("BodyType"));
}

#[test]
fn parses_get_item_body_html() {
    let xml = r#"<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">
  <soap:Body>
<m:GetItemResponse xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages">
  <m:ResponseMessages>
    <m:GetItemResponseMessage>
      <m:Items>
        <t:Message>
          <t:Body BodyType="HTML">&lt;p&gt;你好 &amp; hello&lt;/p&gt;</t:Body>
        </t:Message>
      </m:Items>
    </m:GetItemResponseMessage>
  </m:ResponseMessages>
</m:GetItemResponse>
  </soap:Body>
</soap:Envelope>"#;
    let body = parse_get_item_body(xml).unwrap();
    assert_eq!(body.html.as_deref(), Some("<p>你好 & hello</p>"));
    assert!(body.text.is_empty());
    assert!(body.raw.contains("你好"));
}

#[test]
fn parses_get_item_body_text() {
    let xml = r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/">
  <s:Body>
<m:GetItemResponse xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages"
    xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">
  <m:ResponseMessages>
    <m:GetItemResponseMessage>
      <m:Items>
        <t:Message>
          <t:Body BodyType="Text">plain body line</t:Body>
        </t:Message>
      </m:Items>
    </m:GetItemResponseMessage>
  </m:ResponseMessages>
</m:GetItemResponse>
  </s:Body>
</s:Envelope>"#;
    let body = parse_get_item_body(xml).unwrap();
    assert_eq!(body.text, "plain body line");
    assert!(body.html.is_none());
}

#[test]
fn get_item_body_parses_only_visible_recipients_and_reply_target() {
    let request = build_get_item_request("Exchange2013", "ABC");
    assert!(request.contains("message:ToRecipients"));
    assert!(request.contains("message:CcRecipients"));
    assert!(request.contains("message:ReplyTo"));
    assert!(!request.contains("message:BccRecipients"));
    let body = parse_get_item_body(r#"
        <t:Message>
          <t:Body BodyType="Text">hello</t:Body>
          <t:ToRecipients><t:Mailbox><t:Name>Jane &amp; Lee</t:Name>
            <t:EmailAddress>to@example.test</t:EmailAddress></t:Mailbox></t:ToRecipients>
          <t:CcRecipients><t:Mailbox><t:EmailAddress>cc@example.test</t:EmailAddress></t:Mailbox></t:CcRecipients>
          <t:BccRecipients><t:Mailbox><t:EmailAddress>blind@example.test</t:EmailAddress></t:Mailbox></t:BccRecipients>
          <t:ReplyTo><t:Mailbox><t:EmailAddress>reply@example.test</t:EmailAddress></t:Mailbox></t:ReplyTo>
        </t:Message>"#).expect("reply headers decoded");
    assert_eq!(body.to[0].display_name.as_deref(), Some("Jane & Lee"));
    assert_eq!(body.to[0].address, "to@example.test");
    assert_eq!(body.cc[0].address, "cc@example.test");
    assert_eq!(body.reply_to[0].address, "reply@example.test");
}

#[test]
fn parses_find_item_response() {
    let xml = r#"<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">
  <soap:Body>
<m:FindItemResponse xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages">
  <m:ResponseMessages>
    <m:FindItemResponseMessage>
      <m:RootFolder>
        <t:Items>
          <t:Message>
            <t:ItemId Id="AAA111" ChangeKey="CK1"/>
            <t:Subject>Quarterly report</t:Subject>
            <t:IsRead>false</t:IsRead>
            <t:From><t:Mailbox><t:EmailAddress>boss@corp.com</t:EmailAddress></t:Mailbox></t:From>
          </t:Message>
          <t:Message>
            <t:ItemId Id="AAA222" ChangeKey="CK2"/>
            <t:Subject>Lunch?</t:Subject>
            <t:IsRead>true</t:IsRead>
            <t:From><t:Mailbox><t:EmailAddress>peer@corp.com</t:EmailAddress></t:Mailbox></t:From>
          </t:Message>
        </t:Items>
      </m:RootFolder>
    </m:FindItemResponseMessage>
  </m:ResponseMessages>
</m:FindItemResponse>
  </soap:Body>
</soap:Envelope>"#;
    let items = parse_items_response(xml).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_id, "AAA111");
    assert_eq!(items[0].change_key, "CK1");
    assert_eq!(items[0].subject, "Quarterly report");
    assert_eq!(items[0].from, "boss@corp.com");
    assert!(!items[0].is_read);
    assert!(items[1].is_read);
    assert_eq!(items[1].from, "peer@corp.com");
}

#[test]
fn self_closing_from_does_not_bleed_recipient_into_sender() {
    // 草稿/系统邮件常见自闭合 <t:From/>；其后的 ToRecipients/EmailAddress 不得被当成 from。
    let xml = r#"<Items xmlns:t="x">
      <t:Message>
        <t:ItemId Id="D1" ChangeKey="K"/>
        <t:Subject>Draft</t:Subject>
        <t:From/>
        <t:ToRecipients><t:Mailbox><t:EmailAddress>to@corp.com</t:EmailAddress></t:Mailbox></t:ToRecipients>
      </t:Message>
      <t:Message>
        <t:ItemId Id="D2" ChangeKey="K"/>
        <t:Subject>Next</t:Subject>
        <t:From><t:Mailbox><t:EmailAddress>real@corp.com</t:EmailAddress></t:Mailbox></t:From>
      </t:Message>
    </Items>"#;
    let items = parse_items_response(xml).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0].from, "",
        "自闭合 From 的邮件发件人应为空，不被收件人覆盖"
    );
    assert_eq!(
        items[1].from, "real@corp.com",
        "后续条目 from 不被前条残留状态污染"
    );
}

#[test]
fn find_item_error_response_is_not_empty_success() {
    let xml = r#"<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/">
  <soap:Body>
<m:FindItemResponse xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages">
  <m:ResponseMessages>
    <m:FindItemResponseMessage ResponseClass="Error">
      <m:MessageText>Access is denied.</m:MessageText>
    </m:FindItemResponseMessage>
  </m:ResponseMessages>
</m:FindItemResponse>
  </soap:Body>
</soap:Envelope>"#;
    let error = parse_items_response(xml).expect_err("error class must not parse as empty list");
    assert!(error.to_string().contains("EWS_FIND_ITEM_FAILED"));
}

#[test]
fn ews_receipt_time_wins_regardless_of_property_order() {
    let items = super::item_resp::parse_items_response(r#"<Items><Message>
        <ItemId Id="with-date"/><DateTimeSent>2020-02-02T11:00:00Z</DateTimeSent>
        <DateTimeReceived>2021-02-02T11:00:00Z</DateTimeReceived><DateTimeCreated>2026-02-02T11:00:00Z</DateTimeCreated>
        </Message><Message><ItemId Id="missing"/><DateTimeCreated>2026-02-02T11:00:00Z</DateTimeCreated>
        </Message></Items>"#).unwrap();
    assert_eq!(items[0].date_received, "2021-02-02T11:00:00Z");
    assert!(items[1].date_received.is_empty());
}
