use super::*;
use mailbox_core::SpecialUse;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn list_and_xlist_resolve_roles_without_mistaking_nested_names() {
    for role_extension in ["SPECIAL-USE", "XLIST", ""] {
        let (client, server) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut wire = BufReader::new(server);
            loop {
                let mut line = String::new();
                if wire.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                let reply = if command == "CAPABILITY" {
                    format!("* CAPABILITY IMAP4rev1 {role_extension}\r\n{tag} OK done\r\n")
                } else if command.contains(r#""""#) {
                    let response = if role_extension == "XLIST" {
                        "XLIST"
                    } else {
                        "LIST"
                    };
                    if role_extension == "SPECIAL-USE" {
                        assert!(command.ends_with("RETURN (SPECIAL-USE)"));
                    }
                    assert!(command.starts_with(response));
                    let explicit = if role_extension.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "* {response} (\\Trash) \".\" \"Projects.Bin\"\r\n* {response} (\\Spam) \".\" \"Unsolicited\"\r\n"
                        )
                    };
                    format!(
                        "{explicit}* {response} () \".\" \"Projects\"\r\n* {response} () \".\" \"Projects.Trash\"\r\n* {response} () \".\" \"Reports.Junk\"\r\n* {response} () \".\" \"Trash\"\r\n* {response} () \".\" \"INBOX.Junk\"\r\n* {response} (\\All) \".\" \"Everything\"\r\n{tag} OK done\r\n"
                    )
                } else {
                    assert!(command.starts_with("LOGIN "));
                    format!("{tag} OK login\r\n")
                };
                wire.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut session = async_imap::Client::new(client)
            .login("fixture", "fixture")
            .await
            .unwrap();
        let folders = folders_on_session(&mut session, Uuid::nil()).await.unwrap();
        let role = |path| {
            folders
                .iter()
                .find(|(folder, _)| folder.path == path)
                .and_then(|(folder, _)| folder.special_use)
        };
        assert_eq!(role("Projects.Trash"), None);
        assert_eq!(role("Reports.Junk"), None);
        assert_eq!(role("Trash"), None);
        assert_eq!(role("INBOX.Junk"), None);
        assert!(role("Everything").is_some());
        let folder = |path| {
            folders
                .iter()
                .find(|(folder, _)| folder.path == path)
                .unwrap()
        };
        assert_eq!(
            folder("Projects.Trash").0.parent_id,
            Some(folder("Projects").0.id)
        );
        assert_eq!(folder("Projects").1, Some('.'));
        if !role_extension.is_empty() {
            assert_eq!(role("Projects.Bin"), Some(SpecialUse::Trash));
            assert_eq!(role("Unsolicited"), Some(SpecialUse::System));
        }
        drop(session);
        server.await.unwrap();
    }
}
