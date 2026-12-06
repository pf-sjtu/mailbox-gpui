use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

pub(super) const EMAIL: &str = "greenmail-fixture@example.test";
pub(super) const PASSWORD: &str = "loopback-only-test-password";
const JAVA_LAUNCHER: &str = r#"
import com.icegreen.greenmail.util.GreenMail;
import com.icegreen.greenmail.util.ServerSetup;

class MailboxGreenMail {
    public static void main(String[] args) throws Exception {
        var servers = new ServerSetup[] {
            new ServerSetup(0, "127.0.0.1", "imaps"),
            new ServerSetup(0, "127.0.0.1", "smtps")
        };
        var greenmail = new GreenMail(servers);
        greenmail.start();
        try {
            greenmail.setUser(args[0], args[0], args[1]);
            System.out.printf("MAILBOX_PORTS %d %d%n",
                greenmail.getImaps().getPort(), greenmail.getSmtps().getPort());
            System.in.read();
        } finally {
            greenmail.stop();
        }
    }
}
"#;

pub(super) struct Sandbox(Child);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.0.stdin.take();
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

pub(super) async fn greenmail(directory: &Path) -> (Sandbox, u16, u16) {
    let jar = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/sandbox/greenmail-standalone-2.1.8.jar");
    assert!(jar.is_file(), "需先配置 tools/sandbox 中的 GreenMail jar");
    let source = directory.join("MailboxGreenMail.java");
    fs::write(&source, JAVA_LAUNCHER).unwrap();
    let mut launch = Command::new("java");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        launch.creation_flags(0x0800_0000);
    }
    let mut sandbox = Sandbox(
        launch
            .arg("-Dgreenmail.startup.timeout=10000")
            .arg("--class-path")
            .arg(jar)
            .arg(source)
            .args([EMAIL, PASSWORD])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = sandbox.0.stdout.take().unwrap();
    let ports = tokio::time::timeout(
        Duration::from_secs(25),
        tokio::task::spawn_blocking(move || {
            for line in BufReader::new(stdout).lines() {
                let line = line.unwrap();
                if let Some(ports) = line.strip_prefix("MAILBOX_PORTS ") {
                    let (imap, smtp) = ports.split_once(' ').unwrap();
                    return (imap.parse::<u16>().unwrap(), smtp.parse::<u16>().unwrap());
                }
            }
            panic!("GreenMail 没有报告回环端口");
        }),
    )
    .await
    .unwrap()
    .unwrap();
    (sandbox, ports.0, ports.1)
}
