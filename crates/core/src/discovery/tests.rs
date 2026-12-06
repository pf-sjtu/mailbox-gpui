use super::*;

const AUTOCONFIG_XML: &str = r#"
<clientConfig version="1.1">
  <emailProvider id="example.com">
<domain>example.com</domain>
<incomingServer type="imap">
  <hostname>imap.example.com</hostname>
  <port>993</port>
  <socketType>SSL</socketType>
  <authentication>password-cleartext</authentication>
  <username>%EMAILADDRESS%</username>
</incomingServer>
<outgoingServer type="smtp">
  <hostname>smtp.example.com</hostname>
  <port>587</port>
  <socketType>STARTTLS</socketType>
  <authentication>password-cleartext</authentication>
  <username>%EMAILADDRESS%</username>
</outgoingServer>
  </emailProvider>
</clientConfig>
"#;

const MICROSOFT_AUTODISCOVER_XML: &str = r#"
<Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/responseschema/2006">
  <Response xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a">
<Account>
  <Protocol>
    <Type>IMAP</Type>
    <Server>imap.example.com</Server>
    <Port>993</Port>
    <SSL>on</SSL>
  </Protocol>
  <Protocol>
    <Type>SMTP</Type>
    <Server>smtp.example.com</Server>
    <Port>587</Port>
    <SSL>off</SSL>
  </Protocol>
</Account>
  </Response>
</Autodiscover>
"#;

#[test]
fn parses_mozilla_autoconfig_xml() {
    let resolved =
        parse_mozilla_autoconfig(AUTOCONFIG_XML, "user@example.com").expect("autoconfig parses");

    assert_eq!(resolved.domain, "example.com");
    assert_eq!(resolved.protocol, ProtocolKind::ImapSmtp);
    assert_eq!(resolved.incoming.host, "imap.example.com");
    assert_eq!(resolved.incoming.security, SocketSecurity::Ssl);
    assert_eq!(resolved.outgoing.host, "smtp.example.com");
    assert_eq!(resolved.outgoing.security, SocketSecurity::Starttls);
    assert_eq!(resolved.auth_hint, "password-cleartext");
}

#[test]
fn rejects_autoconfig_without_smtp() {
    let xml = r#"
<clientConfig version="1.1">
  <emailProvider id="example.com">
<incomingServer type="imap">
  <hostname>imap.example.com</hostname>
  <port>993</port>
  <socketType>SSL</socketType>
</incomingServer>
  </emailProvider>
</clientConfig>
"#;
    let error = parse_mozilla_autoconfig(xml, "user@example.com").expect_err("smtp is required");

    assert!(matches!(
        error,
        AppError::Validation { code, .. } if code == "AUTOCONFIG_XML_INCOMPLETE"
    ));
}

#[test]
fn builds_mozilla_autoconfig_urls_in_priority_order() {
    let urls = mozilla_autoconfig_urls("Example.COM");

    assert_eq!(
        urls[0],
        "https://autoconfig.example.com/mail/config-v1.1.xml"
    );
    assert_eq!(
        urls[1],
        "https://autoconfig.thunderbird.net/v1.1/example.com"
    );
}

#[test]
fn parses_microsoft_autodiscover_xml() {
    let resolved = parse_microsoft_autodiscover(MICROSOFT_AUTODISCOVER_XML, "user@example.com")
        .expect("Microsoft Autodiscover parses");

    assert_eq!(resolved.domain, "example.com");
    assert_eq!(resolved.protocol, ProtocolKind::ImapSmtp);
    assert_eq!(resolved.incoming.host, "imap.example.com");
    assert_eq!(resolved.incoming.security, SocketSecurity::Ssl);
    assert_eq!(resolved.outgoing.host, "smtp.example.com");
    assert_eq!(resolved.outgoing.security, SocketSecurity::Starttls);
    assert_eq!(resolved.auth_hint, "microsoft_autodiscover");
}

#[test]
fn builds_microsoft_autodiscover_url() {
    let urls = microsoft_autodiscover_urls("Example.COM");

    assert_eq!(
        urls[0],
        "https://autodiscover.example.com/autodiscover/autodiscover.xml"
    );
}

#[test]
fn escapes_microsoft_autodiscover_request_email() {
    let xml = microsoft_autodiscover_request_xml("a&b@example.com");

    assert!(xml.contains("<EMailAddress>a&amp;b@example.com</EMailAddress>"));
}

#[test]
fn builds_srv_query_names_for_mail_services() {
    let names = srv_query_names("Example.COM.");
    assert!(names.is_ok());
    let Ok(names) = names else {
        return;
    };

    assert_eq!(names[0].0, SrvService::Imaps);
    assert_eq!(names[0].1.to_utf8(), "_imaps._tcp.example.com");
    assert_eq!(names[3].0, SrvService::Submission);
    assert_eq!(names[3].1.to_utf8(), "_submission._tcp.example.com");
}

#[test]
fn accepts_valid_imaps_dns_name() {
    let name = dns_name("_imaps._tcp.example.com");

    assert!(matches!(
        name,
        Ok(name) if name.to_utf8() == "_imaps._tcp.example.com"
    ));
}

#[test]
fn rejects_dns_names_with_spaces_or_invalid_characters() {
    for value in ["_imaps._tcp.example .com", "_imaps._tcp.example!.com"] {
        assert!(matches!(
            dns_name(value),
            Err(AppError::Validation { code, .. }) if code == "DNS_NAME_INVALID"
        ));
    }
}

#[test]
fn srv_resolution_prefers_lowest_priority_then_highest_weight() {
    let resolved = resolve_from_srv_records(
        "example.com",
        &[
            SrvRecord {
                service: SrvService::Imap,
                priority: 20,
                weight: 10,
                target: "imap-low.example.com.".to_owned(),
                port: 143,
            },
            SrvRecord {
                service: SrvService::Imaps,
                priority: 10,
                weight: 1,
                target: "imap-secure.example.com.".to_owned(),
                port: 993,
            },
            SrvRecord {
                service: SrvService::Submission,
                priority: 10,
                weight: 1,
                target: "smtp-a.example.com.".to_owned(),
                port: 587,
            },
            SrvRecord {
                service: SrvService::Submission,
                priority: 10,
                weight: 20,
                target: "smtp-b.example.com.".to_owned(),
                port: 587,
            },
        ],
    )
    .expect("srv records resolve");

    assert_eq!(resolved.incoming.host, "imap-secure.example.com");
    assert_eq!(resolved.incoming.security, SocketSecurity::Ssl);
    assert_eq!(resolved.outgoing.host, "smtp-b.example.com");
    assert_eq!(resolved.outgoing.security, SocketSecurity::Starttls);
}
