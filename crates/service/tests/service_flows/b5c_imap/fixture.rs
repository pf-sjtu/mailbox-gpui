//! 有界回环 IMAPS 协议夹具。
use std::{
    io::{BufRead as _, BufReader},
    process::{Child, Command, Stdio},
};

pub(crate) const USER: &str = "loopback@example.test";
pub(crate) const PASSWORD: &str = "fixture-only";

pub(crate) type Step<'a> = (&'a str, &'a str, &'a str);

pub(crate) const OPEN_INBOX: Step<'static> = (
    "EXAMINE \"INBOX\"",
    "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 43] next\r\n",
    "OK [READ-ONLY] examined",
);

pub(crate) struct Imaps {
    child: Child,
    pub(crate) port: u16,
    pub(crate) directory: tempfile::TempDir,
}

fn hidden_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
}

impl Imaps {
    pub(crate) fn start(sessions: &[&[Step<'_>]]) -> Self {
        Self::start_with_script(sessions, include_str!("server.py"))
    }

    pub(crate) fn start_with_script(
        sessions: &(impl serde::Serialize + ?Sized),
        script: &str,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let certificate = hidden_command("openssl")
            .current_dir(directory.path())
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=127.0.0.1",
                "-keyout",
                "server.key",
                "-out",
                "server.pem",
            ])
            .output()
            .unwrap();
        assert!(certificate.status.success(), "生成回环测试证书失败");
        std::fs::write(
            directory.path().join("sessions.json"),
            serde_json::to_vec(sessions).unwrap(),
        )
        .unwrap();
        let mut child = hidden_command("python")
            .current_dir(directory.path())
            .args(["-u", "-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut port = String::new();
        BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut port)
            .unwrap();
        let port = port.trim().parse().expect("回环 TLS 监听端口");
        Self {
            child,
            port,
            directory,
        }
    }

    pub(crate) fn finish(self) {
        let status = self.child.wait_with_output().unwrap().status;
        assert!(
            status.success(),
            "TLS 回环命令校验失败：{}",
            self.directory.path().display()
        );
    }
}
