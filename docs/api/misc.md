## Additional Commands (Quick Reference)

| Command | Module | Description |
|---|---|---|
| `get_app_config` | Settings | Read app-wide configuration flags |
| `app_bridge_manifest` | Bridge | List all registered commands and events |
| `database_encryption_status` | Security | Check SQLCipher encryption state |
| `database_encryption_set` | Security | Enable/disable database encryption |
| `folder_list` | Folders | List folders for an account |
| `folder_create` | Folders | Create a new folder |
| `folder_rename` | Folders | Rename a folder |
| `folder_delete` | Folders | Delete a folder |
| `folder_set_color` | Folders | Set color tag on a folder |
| `saved_search_list` | Search | List saved/virtual folders |
| `saved_search_upsert` | Search | Create or update a saved search |
| `sender_filter_list` | Rules | List sender allow/blocklist rules |
| `sender_filter_upsert` | Rules | Create or update a sender filter |
| `mail_rule_list` | Rules | List mail filtering rules |
| `mail_rule_upsert` | Rules | Create or update a mail rule |
| `mail_rule_delete` | Rules | Delete a mail rule |
| `sieve_compile` | Rules | Compile rules to Sieve script |
| `sieve_deploy` | Rules | Deploy Sieve script via ManageSieve |
| `contact_list` | Contacts | List contacts |
| `contact_upsert` | Contacts | Create or update a contact |
| `contact_delete` | Contacts | Soft-delete a contact |
| `recipient_autocomplete` | Contacts | Autocomplete recipient addresses |
| `identity_list` | Identity | List sending identities |
| `identity_upsert` | Identity | Create or update a sending identity |
| `signature_upsert` | Identity | Create or update a signature |
| `template_list` | Templates | List mail templates |
| `template_render` | Templates | Render a template with variables |
| `compose_send` | Compose | Send an email via SMTP |
| `compose_save_draft` | Compose | Save a draft locally and queue sync |
| `compose_schedule` | Compose | Schedule a draft for later sending |
| `task_upsert` | Tasks | Create or update a task |
| `task_list` | Tasks | List tasks |
| `task_complete` | Tasks | Mark a task as completed |
| `crypto_key_upsert` | Crypto | Create or update a crypto key |
| `crypto_key_list` | Crypto | List crypto keys for an account |
| `crypto_key_set_trust` | Crypto | Update key trust level |
| `tempmail_config_set` | Temp Mail | Configure temp mail worker |
| `temp_mail_create_address` | Temp Mail | Create a temporary address |
| `temp_mail_fetch` | Temp Mail | Fetch mail for a temp address |
