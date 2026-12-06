## ADDED Requirements

### Requirement: Cross-Folder RFC JWZ Message Thread Resolution
Message ingestion and IMAP batch commit SHALL persist `rfc_message_id`, `in_reply_to`, and `references_ids` in SQLite and resolve `thread_id` across all folders (`Inbox`, `Sent`, `Archive`, etc.) belonging to the same `account_id`.

#### Scenario: Reply across Sent and Inbox merges into the same thread
- **WHEN** message A with `rfc_message_id` `<a@example.com>` is stored in `Sent` and reply B with `in_reply_to` `<a@example.com>` (or `references_ids` containing `<a@example.com>`) is stored in `Inbox` under the same `account_id`
- **THEN** both messages share the exact same `thread_id`

#### Scenario: Out-of-order parent arrival merges child thread
- **WHEN** child message B referencing `<a@example.com>` arrives before parent message A with `rfc_message_id` `<a@example.com>`
- **THEN** ingesting message A adopts or merges the matching `thread_id` so A and B share one thread

### Requirement: Sender-Independent Subject Fallback Threading
When neither `in_reply_to` nor `references_ids` matches an existing message in the same account, thread resolution SHALL compute the fallback `thread_id` from `account_id` and `normalize_thread_subject(subject)` without including `from.address`.

#### Scenario: Two participants reply with identical normalized subject without reference headers
- **WHEN** Alice and Bob send messages in the same account with subjects `Project Update` and `Re: Project Update` and no `In-Reply-To`/`References` headers
- **THEN** both messages resolve to the same fallback `thread_id`
