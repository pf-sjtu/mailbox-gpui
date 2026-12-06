use super::*;

#[test]
fn builds_socks5_greeting() {
    assert_eq!(socks5_greeting(false), vec![0x05, 0x01, 0x00]);
    assert_eq!(socks5_greeting(true), vec![0x05, 0x02, 0x00, 0x02]);
}

#[test]
fn parses_method_reply() {
    assert_eq!(
        parse_socks5_method_reply(&[0x05, 0x00]).unwrap(),
        Socks5Method::NoAuth
    );
    assert_eq!(
        parse_socks5_method_reply(&[0x05, 0x02]).unwrap(),
        Socks5Method::UserPass
    );
    assert!(parse_socks5_method_reply(&[0x04, 0x00]).is_err());
    assert!(parse_socks5_method_reply(&[0x05, 0xFF]).is_err());
}

#[test]
fn builds_connect_request_with_domain() {
    let request = socks5_connect_request("mail.example.com", 993).unwrap();
    assert_eq!(&request[0..4], &[0x05, 0x01, 0x00, 0x03]);
    assert_eq!(request[4], 16); // host len
    assert_eq!(&request[5..21], b"mail.example.com");
    assert_eq!(&request[21..23], &993_u16.to_be_bytes());
}

#[test]
fn builds_userpass_request() {
    let request = socks5_userpass_request("u", "pw").unwrap();
    assert_eq!(request, vec![0x01, 1, b'u', 2, b'p', b'w']);
}

#[test]
fn validates_connect_reply() {
    assert!(validate_socks5_connect_reply(&[0x05, 0x00, 0x00, 0x01]).is_ok());
    assert!(validate_socks5_connect_reply(&[0x05, 0x05, 0x00, 0x01]).is_err());
    assert_eq!(socks5_bound_address_len(0x01).unwrap(), 4);
    assert_eq!(socks5_bound_address_len(0x04).unwrap(), 16);
}

#[test]
fn builds_and_parses_http_connect() {
    let request = http_connect_request("mail.example.com", 993, Some(("u", "p")));
    assert!(request.starts_with("CONNECT mail.example.com:993 HTTP/1.1\r\n"));
    assert!(request.contains("Proxy-Authorization: Basic "));
    assert!(parse_http_connect_status("HTTP/1.1 200 Connection established\r\n\r\n").is_ok());
    assert!(parse_http_connect_status("HTTP/1.1 407 Proxy Auth Required\r\n").is_err());
}
