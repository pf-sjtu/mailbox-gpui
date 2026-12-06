use super::*;

#[test]
fn parses_capability_greeting() {
    let greeting = "\"IMPLEMENTATION\" \"Dovecot Pigeonhole\"\r\n\
\"SIEVE\" \"fileinto copy imap4flags vacation\"\r\n\
\"SASL\" \"PLAIN XOAUTH2\"\r\n\
\"STARTTLS\"\r\n\
\"VERSION\" \"1.0\"\r\n\
OK \"Dovecot ready.\"\r\n";
    let caps = parse_capabilities(greeting);
    assert!(caps.starttls);
    assert!(caps.supports_sasl("plain"));
    assert!(caps.supports_sasl("XOAUTH2"));
    assert!(caps.supports_extension("vacation"));
    assert!(!caps.supports_extension("mailbox"));
    assert_eq!(caps.implementation.as_deref(), Some("Dovecot Pigeonhole"));
}

#[test]
fn parses_response_statuses() {
    assert_eq!(parse_response_status("OK"), Some(ManageSieveStatus::Ok));
    assert_eq!(
        parse_response_status("OK \"script stored\""),
        Some(ManageSieveStatus::Ok)
    );
    assert_eq!(
        parse_response_status("NO \"script has errors\""),
        Some(ManageSieveStatus::No {
            code: None,
            message: "script has errors".to_owned()
        })
    );
    assert_eq!(
        parse_response_status("NO [QUOTA/MAXSIZE] \"over quota\""),
        Some(ManageSieveStatus::No {
            code: Some("QUOTA/MAXSIZE".to_owned()),
            message: "over quota".to_owned()
        })
    );
    assert!(parse_response_status("\"SIEVE\" \"x\"").is_none());
}

#[test]
fn builds_literal_commands() {
    assert_eq!(
        putscript_command("rules", 42),
        "PUTSCRIPT \"rules\" {42+}\r\n"
    );
    assert_eq!(checkscript_command(10), "CHECKSCRIPT {10+}\r\n");
    assert_eq!(setactive_command("rules"), "SETACTIVE \"rules\"\r\n");
    assert_eq!(
        putscript_command("a\"b", 3),
        "PUTSCRIPT \"a\\\"b\" {3+}\r\n"
    );
}

#[test]
fn response_complete_detects_status_line() {
    assert!(!response_complete("\"SASL\" \"PLAIN\"\r\n"));
    assert!(response_complete("\"SASL\" \"PLAIN\"\r\nOK\r\n"));
    assert!(response_complete("NO \"err\"\r\n"));
}
