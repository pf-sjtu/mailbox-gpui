//! 真实 TLS/TCP 回环复现。复用应用现有的 `pop3-loopback-fixture` TLS 沙箱特性。
use super::*;
use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{ImapAuthKind, SocketSecurity, SyncPreferences};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

use crate::tests::b5c_imaps as imaps;

const SERVER: &str = r"
import socket
import ssl
import sys
import threading

sys.stdout.reconfigure(encoding='utf-8', errors='replace')
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain('server.pem', 'server.key')
stall_first = sys.argv[1] == 'true'

def serve(raw, number):
    try:
        with context.wrap_socket(raw, server_side=True) as conn:
            conn.settimeout(18)
            print(f'tls {number}', flush=True)
            if stall_first and number == 1:
                assert not conn.recv(1), '客户端在 IMAP 问候前发送了数据'
                return
            conn.sendall(b'* OK [CAPABILITY IMAP4rev1 IDLE] local fixture\r\n')
            with conn.makefile('rb') as messages:
                for line in messages:
                    tag, cmd, *_ = line.rstrip().split()
                    if cmd == b'LOGIN':
                        conn.sendall(tag + b' OK [CAPABILITY IMAP4rev1 IDLE] authenticated\r\n')
                    elif cmd == b'SELECT':
                        conn.sendall(b'* FLAGS (\\Seen)\r\n* 0 EXISTS\r\n* 0 RECENT\r\n' +
                                     tag + b' OK [READ-WRITE] selected\r\n')
                    elif cmd == b'IDLE':
                        conn.sendall(b'+ idling\r\n')
                        print(f'idle {number}', flush=True)
                    else:
                        raise AssertionError('unexpected IMAP command')
    except (ssl.SSLEOFError, ConnectionResetError):
        pass
    finally:
        raw.close()
        print(f'closed {number}', flush=True)

with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
    listener.bind(('127.0.0.1', 0))
    listener.listen()
    print(listener.getsockname()[1], flush=True)
    number = 0
    while True:
        raw, _ = listener.accept()
        number += 1
        print(f'accepted {number}', flush=True)
        threading.Thread(target=serve, args=(raw, number), daemon=True).start()
";

struct Fixture {
    child: Child,
    events: mpsc::UnboundedReceiver<String>,
    port: u16,
    directory: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn hidden_command(executable: &str) -> Command {
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
}

impl Fixture {
    async fn start(stall_first: bool) -> Self {
        let directory = tempfile::tempdir().expect("隔离资料与测试证书目录");
        let certificate = hidden_command("openssl")
            .current_dir(directory.path())
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "2",
                "-subj",
                "/CN=127.0.0.1",
                "-keyout",
                "server.key",
                "-out",
                "server.pem",
            ])
            .output()
            .expect("回环 TLS 夹具需要 OpenSSL");
        assert!(certificate.status.success(), "生成临时 TLS 证书");
        std::fs::write(directory.path().join("server.py"), SERVER).expect("写入回环服务脚本");
        let mut child = hidden_command("python")
            .current_dir(directory.path())
            .args([
                "-u",
                "server.py",
                if stall_first { "true" } else { "false" },
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("回环 TLS 夹具需要 Python");
        let stdout = child.stdout.take().expect("回环服务事件流");
        let (send, events) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for value in BufReader::new(stdout).lines().map_while(Result::ok) {
                if send.send(value).is_err() {
                    break;
                }
            }
        });
        let mut fixture = Self {
            child,
            events,
            port: 0,
            directory,
        };
        fixture.port = fixture.next_event().await.parse().expect("回环监听端口");
        fixture
    }

    async fn next_event(&mut self) -> String {
        tokio::time::timeout(Duration::from_secs(5), self.events.recv())
            .await
            .expect("回环服务等待事件超时")
            .expect("回环服务异常退出")
    }

    async fn expect(&mut self, event: &str) {
        assert_eq!(self.next_event().await, event);
    }
}

fn set_auto_sync(paths: &AppPaths, enabled: bool) {
    use crate::config_commands::{SyncPreferencesSetRequestDto, sync_preferences_set_at};

    let preference = sync_preferences_set_at(
        paths,
        SyncPreferencesSetRequestDto {
            preference: SyncPreferences {
                auto_sync_enabled: enabled,
                ..SyncPreferences::default()
            },
            migrate_only: false,
        },
    )
    .expect("保存隔离同步配置");
    assert_eq!(preference.auto_sync_enabled, enabled);
}

fn connect_fixture(paths: &AppPaths, account: Uuid, folder: Uuid, port: u16) -> bool {
    let paths = paths.clone();
    start_idle_task(
        account,
        async move |_| {
            Ok(IdleContext {
                client: AsyncImapClient::new(ImapConnectionConfig {
                    account_id: account,
                    host: "127.0.0.1".to_owned(),
                    port,
                    security: SocketSecurity::Ssl,
                    timeout: Duration::from_secs(10),
                }),
                username: "fixture".to_owned(),
                secret: "fixture".to_owned(),
                secret_kind: ImapAuthKind::Password,
                mailbox: "INBOX".to_owned(),
                folder_id: folder,
            })
        },
        move || {
            AppConfig::load_from_paths(&paths)
                .expect("读取隔离同步配置")
                .sync
                .is_some_and(|preference| preference.auto_sync_enabled)
        },
        || false,
    )
}

async fn wait_for_slot_release(account: Uuid) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while idle_tasks()
            .lock()
            .expect("IDLE 槽位")
            .contains_key(&account)
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("IDLE 任务及时释放槽位");
}

async fn check_toggle(stall_first: bool) {
    let mut server = Fixture::start(stall_first).await;
    let paths = AppPaths::from_config_dir(server.directory.path().join("profile"));
    let account = Uuid::new_v4();
    let folder = Uuid::new_v4();
    set_auto_sync(&paths, true);
    assert!(connect_fixture(&paths, account, folder, server.port));
    server.expect("accepted 1").await;
    server.expect("tls 1").await;
    if !stall_first {
        server.expect("idle 1").await;
    }

    let stopping = Instant::now();
    set_auto_sync(&paths, false);
    assert!(!idle_suppressed_due(account, Some(folder)));
    set_auto_sync(&paths, true);
    assert!(
        !connect_fixture(&paths, account, folder, server.port),
        "复开发生在旧连接处理取消信号前，必须等待槽位释放"
    );
    tokio::time::timeout(Duration::from_secs(2), server.expect("closed 1"))
        .await
        .expect("TLS/IDLE 连接立即关闭");
    let closed_ms = stopping.elapsed().as_millis();
    wait_for_slot_release(account).await;
    let due = NEXT_DUE.get().expect("回退轮询状态");
    assert!(
        due.lock()
            .expect("轮询状态")
            .get(&(account, Some(folder)))
            .is_some_and(|next| *next <= Instant::now()),
        "IDLE 旧连接退出后，Inbox 应立即到期"
    );
    assert!(connect_fixture(&paths, account, folder, server.port));
    server.expect("accepted 2").await;
    server.expect("tls 2").await;
    server.expect("idle 2").await;
    assert!(idle_suppressed_due(account, Some(folder)));
    assert!(!connect_fixture(&paths, account, folder, server.port));
    set_auto_sync(&paths, false);
    server.expect("closed 2").await;
    wait_for_slot_release(account).await;
    due.lock()
        .expect("轮询状态")
        .remove(&(account, Some(folder)));
    eprintln!(
        "IMAPS IDLE loopback: initial_phase={} close_ms={closed_ms} resumed=true overlap=false",
        if stall_first {
            "waiting_for_greeting"
        } else {
            "idling"
        }
    );
}

#[tokio::test]
#[ignore = "需要 Python、OpenSSL 和单独运行，避免停止其他并行测试的 IDLE"]
async fn settings_cancel_and_restart_one_live_imaps_idle_session() {
    tokio::task::LocalSet::new()
        .run_until(async {
            check_toggle(false).await;
            check_toggle(true).await;
        })
        .await;
}

#[tokio::test]
async fn b5c_idle_cancellation_releases_the_authenticated_inbox_and_makes_poll_due() {
    use mailbox_core::{
        AccountServerConfig, CredentialKind, CredentialTarget, MailServerPreset, SecretStore,
    };
    use mailbox_storage::{AppSecretStore, MailboxStore};

    let Some(paths) = crate::tests::profile::isolated_profile(concat!(
        "runtime::idle::tests_idle_loopback::",
        "b5c_idle_cancellation_releases_the_authenticated_inbox_and_makes_poll_due"
    )) else {
        return;
    };
    let fixture = imaps::Imaps::start(&[&[
        (
            "SELECT \"INBOX\"",
            imaps::OPEN_INBOX.1,
            "OK [READ-WRITE] selected",
        ),
        ("IDLE", "", ""),
    ]]);
    set_auto_sync(&paths, true);
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = crate::tests::account_for_test(imaps::USER);
    let inbox = crate::tests::folder_for_test(owner.id, "INBOX", SpecialUse::Inbox);
    store.insert_account(&owner).unwrap();
    store.insert_folder(&inbox).unwrap();
    let endpoint = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: fixture.port,
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: endpoint.clone(),
            outgoing: endpoint,
            auth_hint: "fixture".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            imaps::PASSWORD,
        )
        .unwrap();
    tokio::task::LocalSet::new()
        .run_until(async {
            assert!(start_idle_task(
                owner.id,
                prepare_idle,
                idle_auto_sync_enabled,
                || false
            ));
            let ready = fixture.directory.path().join("idle-ready");
            tokio::time::timeout(Duration::from_secs(5), async {
                while !ready.is_file() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            assert!(idle_suppressed_due(owner.id, Some(inbox.id)));
            stop_account(owner.id);
            assert!(!idle_suppressed_due(owner.id, Some(inbox.id)));
            wait_for_slot_release(owner.id).await;
            let due = NEXT_DUE
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .remove(&(owner.id, Some(inbox.id)));
            assert!(due.is_some_and(|at| at <= Instant::now()));
        })
        .await;
    fixture.finish();
}
