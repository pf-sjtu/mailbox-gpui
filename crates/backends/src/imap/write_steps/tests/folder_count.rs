use super::*;

#[tokio::test]
async fn imap_status_distinguishes_zero_from_an_omitted_message_count() {
    for (fields, count) in [
        ("MESSAGES 0 UIDVALIDITY 41", Some(0)),
        ("UIDVALIDITY 41", None),
    ] {
        let (client, server) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut wire = BufReader::new(server);
            let mut line = String::new();
            wire.read_line(&mut line).await.unwrap();
            let (tag, _) = line.split_once(' ').unwrap();
            let response = format!("{tag} OK logged in\r\n");
            wire.get_mut().write_all(response.as_bytes()).await.unwrap();
            line.clear();
            wire.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            assert_eq!(command, r#"STATUS "Trash" (MESSAGES UIDVALIDITY)"#);
            let response = format!("* STATUS Trash ({fields})\r\n{tag} OK counts\r\n");
            wire.get_mut().write_all(response.as_bytes()).await.unwrap();
        });
        let mut session = async_imap::Client::new(client)
            .login("fixture", "fixture")
            .await
            .unwrap();
        assert_eq!(
            session.status_messages("Trash").await.unwrap(),
            (count, Some(41))
        );
        server.await.unwrap();
    }
}
