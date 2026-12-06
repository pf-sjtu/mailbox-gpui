use mailbox_core::AppPaths;
use std::{
    ffi::OsString,
    io::Write as _,
    process::{Command, Stdio},
};

pub(crate) fn isolated_profile(test: &str) -> Option<AppPaths> {
    isolated_profile_with_options(test, &[], None)
}

pub(crate) fn isolated_profile_with_options(
    test: &str,
    args: &[&str],
    input: Option<&[u8]>,
) -> Option<AppPaths> {
    isolated_profile_with_path_args(test, |_| args.iter().map(OsString::from).collect(), input)
}

pub(crate) fn isolated_profile_with_path_args(
    test: &str,
    args: impl FnOnce(&AppPaths) -> Vec<OsString>,
    input: Option<&[u8]>,
) -> Option<AppPaths> {
    const CHILD_PROFILE: &str = "MAILBOX_APP_SERVICE_TEST_PROFILE";
    if let Some(home) = std::env::var_os(CHILD_PROFILE) {
        let expected = AppPaths::from_home_dir(home);
        assert_eq!(AppPaths::default_paths().unwrap(), expected);
        return Some(expected);
    }
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
        .args([
            "--exact",
            test,
            "--nocapture",
            "--include-ignored",
            "--",
            "--observe-runtime",
        ])
        .args(args(&AppPaths::from_home_dir(home.path())))
        .env("USERPROFILE", home.path())
        .env("HOME", home.path())
        .env("APPDATA", home.path().join("AppData/Roaming"))
        .env("LOCALAPPDATA", home.path().join("AppData/Local"))
        .env(CHILD_PROFILE, home.path());
    let result = if let Some(input) = input {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    } else {
        command.output().unwrap()
    };
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("1 passed; 0 failed"),
        "{}\n{stdout}{}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    None
}
