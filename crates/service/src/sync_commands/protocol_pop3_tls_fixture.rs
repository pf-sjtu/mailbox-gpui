use super::*;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};

const HEADER: &str = "From: fixture@example.test\r\nSubject: POP3 by UIDL\r\nContent-Type: multipart/mixed; boundary=fixture\r\n";
const PARTS: &str = "\r\n--fixture\r\nContent-Type: text/plain\r\n\r\nPOP3 stable body\r\n--fixture\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=fixture.bin\r\nContent-Transfer-Encoding: base64\r\n\r\nAAEC\r\n--fixture--\r\n";
const FIXTURE_SERVER: &str = r"
from pathlib import Path
import socket
import ssl
import sys

sys.stdout.reconfigure(encoding='utf-8', errors='replace')
header = Path('headers.eml').read_bytes()
mime = Path('body.eml').read_bytes()
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain('server.pem', 'server.key')
with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as server:
    server.bind(('127.0.0.1', 0))
    server.listen()
    server.settimeout(5)
    print(server.getsockname()[1], flush=True)
    for number, operation in ((2, b'TOP 2 0'), (7, b'TOP 7 0'), (1, b'RETR 1')):
        socket_conn, _ = server.accept()
        with context.wrap_socket(socket_conn, server_side=True) as conn:
            conn.settimeout(5)
            conn.sendall(b'+OK fixture\r\n')
            with conn.makefile('rb') as messages:
                while True:
                    command = messages.readline().rstrip(b'\r\n')
                    if command in (b'USER fixture', b'PASS fixture', b'QUIT'):
                        reply = b'+OK\r\n'
                    elif command == b'UIDL':
                        reply = f'+OK\r\n{number} fixture-uidl\r\n.\r\n'.encode('ascii')
                    elif command == operation and operation.startswith(b'TOP '):
                        reply = b'+OK\r\n' + header + b'\r\n.\r\n'
                    elif command == operation and operation.startswith(b'RETR '):
                        reply = b'+OK\r\n' + mime + b'.\r\n'
                    else:
                        raise AssertionError('Unexpected fixture command')
                    conn.sendall(reply)
                    if command == b'QUIT':
                        break
";

fn hidden_command(executable: &str) -> Command {
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn openssl(directory: &Path, args: &[&str]) {
    let result = hidden_command("openssl")
        .current_dir(directory)
        .args(args)
        .output()
        .expect("回环 TLS 夹具需要 OpenSSL");
    assert!(result.status.success(), "OpenSSL 夹具命令失败：{}", args[0]);
}

fn fixture_ca(directory: &Path) -> Vec<u8> {
    openssl(
        directory,
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "2",
            "-subj",
            "/CN=Mailbox Loopback Test CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
            "-keyout",
            "root.key",
            "-out",
            "root.pem",
        ],
    );
    openssl(
        directory,
        &[
            "req",
            "-new",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=127.0.0.1",
            "-keyout",
            "server.key",
            "-out",
            "server.csr",
        ],
    );
    fs::write(directory.join("server.ext"), "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n").unwrap();
    openssl(
        directory,
        &[
            "x509",
            "-req",
            "-in",
            "server.csr",
            "-CA",
            "root.pem",
            "-CAkey",
            "root.key",
            "-CAcreateserial",
            "-days",
            "2",
            "-extfile",
            "server.ext",
            "-out",
            "server.pem",
        ],
    );
    openssl(
        directory,
        &[
            "x509", "-in", "root.pem", "-outform", "DER", "-out", "root.der",
        ],
    );
    fs::read(directory.join("root.der")).unwrap()
}

async fn serve_fixture(directory: &Path) -> (Child, u16) {
    fs::write(directory.join("serve.py"), FIXTURE_SERVER).unwrap();
    fs::write(directory.join("headers.eml"), HEADER).unwrap();
    fs::write(directory.join("body.eml"), format!("{HEADER}{PARTS}")).unwrap();
    let mut child = hidden_command("python")
        .current_dir(directory)
        .args(["-u", "serve.py"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("回环 TLS 夹具需要 Python");
    let stdout = child.stdout.take().unwrap();
    let port = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::task::spawn_blocking(move || {
            let mut port = String::new();
            BufReader::new(stdout).read_line(&mut port).unwrap();
            port.trim().parse::<u16>().expect("夹具应输出回环端口")
        }),
    )
    .await
    .unwrap()
    .unwrap();
    (child, port)
}

#[tokio::test]
async fn pop3_tls_snapshot_then_cold_reader_uses_the_same_message_id_and_cache() {
    let fixture = tempfile::tempdir().unwrap();
    let ca = fixture_ca(fixture.path());
    let (mut server, port) = serve_fixture(fixture.path()).await;
    let mut account = crate::tests::account_for_test("reader@example.test");
    account.protocol = ProtocolKind::Pop3Smtp;
    let client = Pop3Client::new(Pop3ConnectionConfig {
        account_id: account.id,
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(5),
    })
    .with_loopback_tls_root(ca)
    .unwrap();
    let backend = Pop3Backend::new(
        client,
        Pop3BackendAuth {
            username: "fixture".to_owned(),
            secret: "fixture".to_owned(),
        },
    );
    let folder = backend.list_folders().await.unwrap().remove(0);
    let envelope = backend
        .fetch_envelopes(folder.id, 0, 1)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(envelope.subject, "POP3 by UIDL");
    let renumbered = backend
        .fetch_envelopes(folder.id, 0, 1)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(renumbered.id, envelope.id);
    assert_eq!(renumbered.subject, envelope.subject);

    let paths = AppPaths::from_config_dir(fixture.path().join("profile"));
    let database = DbService::open_app(&paths).unwrap();
    let store = Arc::new(Mutex::new(MailboxStore::open_app_database(&paths).unwrap()));
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    {
        let guard = store.lock().unwrap();
        guard.insert_account(&account).unwrap();
        guard.upsert_folder(&folder).unwrap();
        guard.insert_message_envelope(&envelope).unwrap();
    }
    let message_id = envelope.id;
    assert!(
        complete_body_state(&database, message_id)
            .await
            .unwrap()
            .reference
            .is_none()
    );
    let fetched = fetch_pop3_body(&backend, message_id).await.unwrap();
    assert_eq!(fetched.raw, format!("{HEADER}{PARTS}").into_bytes());
    assert!(fetched.imap_mapping.is_none());
    persist_full_body(&blobs, &store, message_id, &fetched.raw, None).unwrap();
    let status = tokio::task::spawn_blocking(move || server.wait().unwrap())
        .await
        .unwrap();
    assert!(status.success());

    let state = complete_body_state(&database, message_id).await.unwrap();
    let cached = read_cached_body(
        &database,
        &blobs,
        message_id,
        &state,
        body_cache::current_epoch(),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(cached.text.contains("POP3 stable body"));
    assert_eq!(cached.attachments.len(), 1);
    assert!(!cached.downloaded);
}
