use super::*;
use quick_xml::events::Event;

impl EwsClient {
    /// Resolve a distinguished folder to the opaque ID returned by `GetItem`.
    ///
    /// # Errors
    /// Returns an error when Exchange cannot identify the folder.
    pub async fn distinguished_folder_identity(
        &self,
        auth: &EwsAuth,
        name: &str,
    ) -> AppResult<String> {
        let body = soap_envelope(
            &self.config.server_version,
            &format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"folder:DisplayName\"/></t:AdditionalProperties></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"{}\"/></m:FolderIds></m:GetFolder>",
                xml_escape(name),
            ),
        );
        let response = self.post_soap(auth, &body).await?;
        let folders = parse_find_folder_response(&response)?;
        match folders.as_slice() {
            [folder] => folder.folder_id.clone().filter(|id| !id.is_empty()),
            _ => None,
        }
        .ok_or_else(|| parse_error("GetFolder did not return one folder identity"))
    }

    /// Find candidates for one Internet Message-ID within a specific remote folder.
    ///
    /// # Errors
    /// Returns an error for rejected searches, incomplete results or invalid item evidence.
    pub async fn find_move_candidates(
        &self,
        auth: &EwsAuth,
        folder: &str,
        message_id: &str,
    ) -> AppResult<Vec<EwsItem>> {
        let (folder, message_id) = (xml_escape(folder), xml_escape(message_id));
        let body = soap_envelope(
            &self.config.server_version,
            &format!(
                "<m:FindItem Traversal=\"Shallow\">\
             <m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"message:InternetMessageId\"/></t:AdditionalProperties></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"2\" Offset=\"0\" BasePoint=\"Beginning\"/>\
             <m:Restriction><t:IsEqualTo><t:FieldURI FieldURI=\"message:InternetMessageId\"/>\
             <t:FieldURIOrConstant><t:Constant Value=\"{message_id}\"/></t:FieldURIOrConstant>\
             </t:IsEqualTo></m:Restriction><m:ParentFolderIds><t:FolderId Id=\"{folder}\"/>\
             </m:ParentFolderIds></m:FindItem>"
            ),
        );
        let response = self.post_soap(auth, &body).await?;
        let candidates = parse_items_response(&response)?;
        let mut reader = quick_xml::Reader::from_str(&response);
        loop {
            match reader
                .read_event()
                .map_err(|error| parse_error(error.to_string()))?
            {
                Event::Start(tag) | Event::Empty(tag)
                    if tag.local_name().as_ref() == b"RootFolder" =>
                {
                    let mut complete = false;
                    let mut total = None;
                    for attr in tag.attributes().flatten() {
                        match attr.key.as_ref() {
                            b"IncludesLastItemInRange" => complete = attr.value.as_ref() == b"true",
                            b"TotalItemsInView" => {
                                total = std::str::from_utf8(&attr.value)
                                    .ok()
                                    .and_then(|raw| raw.parse::<usize>().ok());
                            }
                            _ => {}
                        }
                    }
                    if (complete && total == Some(candidates.len())) || candidates.len() > 1 {
                        return Ok(candidates);
                    }
                    break;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Err(parse_error(
            "FindItem did not return a complete candidate range",
        ))
    }
}
