import imaplib
import smtplib
import socket
import ssl
import urllib.error
import urllib.request
from email.message import EmailMessage
from pathlib import Path
from urllib.parse import quote

from probe_common import (
    Account, ExchangeConfig, HttpResult, ServerConfig, TempAddress,
    env_value, login_username, read_secret, target_name, temp_email_base_url
)

def probe_imap(account: Account, config: ServerConfig, timeout: int) -> tuple[bool, str]:
    secret = read_secret(target_name(account.account_id, "imap_password"))
    if not secret:
        return False, "imap_password missing"
    socket.setdefaulttimeout(timeout)
    try:
        if config.imap_security == "starttls":
            client = imaplib.IMAP4(config.imap_host, config.imap_port, timeout=timeout)
            client.starttls(ssl_context=ssl.create_default_context())
        else:
            client = imaplib.IMAP4_SSL(config.imap_host, config.imap_port, timeout=timeout)
        with client:
            typ, capabilities = client.capability()
            capability_count = len(capabilities[0].split()) if typ == "OK" and capabilities else 0
            client.login(login_username(account), secret)
            typ, _ = client.select("INBOX", readonly=True)
            if typ != "OK":
                return False, f"readonly SELECT INBOX failed: {typ}"
            return True, f"capabilities={capability_count}, inbox_readonly=ok"
    except Exception as error:
        return False, str(error)


def probe_smtp(account: Account, config: ServerConfig, timeout: int) -> tuple[bool, str]:
    secret = read_secret(target_name(account.account_id, "smtp_password"))
    if not secret:
        return False, "smtp_password missing"
    if account.read_only:
        return False, "skipped for read_only account"
    try:
        if config.smtp_security == "starttls":
            client = smtplib.SMTP(config.smtp_host, config.smtp_port, timeout=timeout)
        else:
            client = smtplib.SMTP_SSL(config.smtp_host, config.smtp_port, timeout=timeout)
        with client:
            code, _ = client.ehlo()
            if code >= 400:
                return False, f"EHLO failed: {code}"
            if config.smtp_security == "starttls":
                client.starttls(context=ssl.create_default_context())
                client.ehlo()
            client.login(login_username(account), secret)
            return True, "smtp_login=ok, no message sent"
    except Exception as error:
        return False, str(error)


def send_self_smtp(account: Account, config: ServerConfig, timeout: int) -> tuple[bool, str]:
    if not account.allow_self_send_tests:
        return False, "account policy does not allow self-send tests"
    secret = read_secret(target_name(account.account_id, "smtp_password"))
    if not secret:
        return False, "smtp_password missing"
    message = EmailMessage()
    message["From"] = account.email
    message["To"] = account.email
    message["Subject"] = "mailbox self-test"
    message.set_content("mailbox SMTP self-test; no external recipient.")
    try:
        if config.smtp_security == "starttls":
            with smtplib.SMTP(config.smtp_host, config.smtp_port, timeout=timeout) as client:
                client.ehlo()
                client.starttls(context=ssl.create_default_context())
                client.ehlo()
                client.login(login_username(account), secret)
                client.send_message(message)
        else:
            with smtplib.SMTP_SSL(config.smtp_host, config.smtp_port, timeout=timeout) as client:
                client.ehlo()
                client.login(login_username(account), secret)
                client.send_message(message)
        return True, f"sent self-test to {account.email}"
    except Exception as error:
        return False, str(error)


def ews_url(config: ExchangeConfig) -> str:
    return f"https://{config.host}:{config.port}/EWS/Exchange.asmx"


def ews_request(account: Account, config: ExchangeConfig, body: str, timeout: int) -> HttpResult:
    import base64

    secret = read_secret(target_name(account.account_id, "imap_password"))
    if not secret:
        raise RuntimeError("imap_password missing for Exchange account")
    credentials = f"{login_username(account)}:{secret}".encode("utf-8")
    headers = {
        "Content-Type": "text/xml; charset=utf-8",
        "Authorization": f"Basic {base64.b64encode(credentials).decode('ascii')}",
        "User-Agent": "mailbox-protocol-probe/0.1",
    }
    request = urllib.request.Request(
        ews_url(config),
        data=body.encode("utf-8"),
        headers=headers,
        method="POST",
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return HttpResult(
                response.status,
                dict(response.headers.items()),
                response.read().decode("utf-8", errors="replace"),
            )
    except urllib.error.HTTPError as error:
        return HttpResult(
            error.code,
            dict(error.headers.items()),
            error.read().decode("utf-8", errors="replace"),
        )


def ews_request_ntlm(account: Account, config: ExchangeConfig, body: str, timeout: int) -> HttpResult:
    try:
        import requests
        from requests_ntlm import HttpNtlmAuth
    except ImportError as error:
        raise RuntimeError("requests_ntlm missing; cannot authenticate EWS NTLM") from error

    secret = read_secret(target_name(account.account_id, "imap_password"))
    if not secret:
        raise RuntimeError("imap_password missing for Exchange account")
    response = requests.post(
        ews_url(config),
        data=body.encode("utf-8"),
        headers={
            "Content-Type": "text/xml; charset=utf-8",
            "User-Agent": "mailbox-protocol-probe/0.1",
        },
        auth=HttpNtlmAuth(login_username(account), secret),
        timeout=timeout,
    )
    return HttpResult(response.status_code, dict(response.headers.items()), response.text)


def ews_request_with_auth(account: Account, config: ExchangeConfig, body: str, timeout: int) -> HttpResult:
    result = ews_request(account, config, body, timeout)
    auth_header = auth_header_summary(result)
    if result.status == 401 and "NTLM" in auth_header.upper():
        return ews_request_ntlm(account, config, body, timeout)
    return result


def auth_header_summary(result: HttpResult) -> str:
    values = [
        value
        for key, value in result.headers.items()
        if key.lower() == "www-authenticate"
    ]
    return "; ".join(values)


def probe_exchange(account: Account, config: ExchangeConfig, timeout: int) -> tuple[bool, str]:
    body = """<?xml version="1.0" encoding="utf-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">
  <soap:Header>
    <t:RequestServerVersion Version="Exchange2013" />
  </soap:Header>
  <soap:Body>
    <GetFolder xmlns="http://schemas.microsoft.com/exchange/services/2006/messages">
      <FolderShape>
        <t:BaseShape>IdOnly</t:BaseShape>
      </FolderShape>
      <FolderIds>
        <t:DistinguishedFolderId Id="inbox" />
      </FolderIds>
    </GetFolder>
  </soap:Body>
</soap:Envelope>"""
    try:
        result = ews_request_with_auth(account, config, body, timeout)
    except Exception as error:
        return False, str(error)
    if result.status == 200 and "NoError" in result.body:
        return True, "ews_get_inbox=ok"
    auth_header = auth_header_summary(result)
    if result.status == 401 and auth_header:
        return False, f"HTTP 401 auth={auth_header}; Basic probe cannot authenticate if Basic is absent"
    return False, f"HTTP {result.status}: {result.body[:240]}"


def send_self_exchange(account: Account, config: ExchangeConfig, timeout: int) -> tuple[bool, str]:
    if not account.read_only:
        return False, "Exchange self-send probe is only enabled for constrained read_only company account"
    subject = "mailbox exchange self-test"
    body = f"""<?xml version="1.0" encoding="utf-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
               xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">
  <soap:Header>
    <t:RequestServerVersion Version="Exchange2013" />
  </soap:Header>
  <soap:Body>
    <CreateItem MessageDisposition="SendAndSaveCopy" xmlns="http://schemas.microsoft.com/exchange/services/2006/messages">
      <SavedItemFolderId>
        <t:DistinguishedFolderId Id="sentitems" />
      </SavedItemFolderId>
      <Items>
        <t:Message>
          <t:Subject>{subject}</t:Subject>
          <t:Body BodyType="Text">mailbox Exchange self-send test; recipient is self only.</t:Body>
          <t:ToRecipients>
            <t:Mailbox><t:EmailAddress>{account.email}</t:EmailAddress></t:Mailbox>
          </t:ToRecipients>
        </t:Message>
      </Items>
    </CreateItem>
  </soap:Body>
</soap:Envelope>"""
    try:
        result = ews_request_with_auth(account, config, body, timeout)
    except Exception as error:
        return False, str(error)
    if result.status == 200 and "NoError" in result.body:
        return True, f"sent Exchange self-test to {account.email}"
    auth_header = auth_header_summary(result)
    if result.status == 401 and auth_header:
        return False, f"HTTP 401 auth={auth_header}; Basic probe cannot authenticate if Basic is absent"
    return False, f"HTTP {result.status}: {result.body[:240]}"


def request_json(
    config_dir: Path,
    method: str,
    path: str,
    body: dict | None,
    headers: dict[str, str],
    timeout: int,
) -> dict:
    base_url = temp_email_base_url(config_dir)
    if not base_url:
        raise RuntimeError("temp_mail.worker_domain or MAILBOX_TEMP_EMAIL_BASE_URL missing")
    data = json.dumps(body).encode("utf-8") if body is not None else None
    merged_headers = {
        "Accept": "application/json",
        "User-Agent": (
            "Mozilla/5.0 (Windows NT 10.0; Win64; ARM64) "
            "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36"
        ),
    }
    if body is not None:
        merged_headers["Content-Type"] = "application/json"
    merged_headers.update(headers)
    request = urllib.request.Request(f"{base_url}{path}", data=data, headers=merged_headers, method=method)
    with urllib.request.urlopen(request, timeout=timeout) as response:
        text = response.read().decode("utf-8")
    return json.loads(text) if text.strip() else {}


def probe_temp_address(config_dir: Path, address: TempAddress, timeout: int, password: str | None) -> tuple[bool, str]:
    domain = temp_email_domain(config_dir)
    if not domain:
        return False, "temp_mail.email_domain or MAILBOX_TEMP_EMAIL_DOMAIN missing"
    if email_domain(address.address) != domain:
        return False, f"address domain does not match {domain}"
    try:
        account_id = deterministic_id("account", address.address)
        jwt = read_secret(target_name(account_id, "temp_email_jwt"))
        if not jwt:
            body = {"address": address.address}
            if password:
                body["password"] = password
            login = request_json(config_dir, "POST", "/api/address_login", body, {}, timeout)
            jwt = login.get("jwt")
        if not jwt:
            return False, "temp_email_jwt missing and address_login response missing jwt"
        mails = request_json(
            config_dir,
            "GET",
            "/api/mails?limit=50&offset=0",
            None,
            {"Authorization": f"Bearer {jwt}"},
            timeout,
        )
        items = mails.get("items", [])
        return True, f"mails={len(items) if isinstance(items, list) else 'unknown'}"
    except urllib.error.HTTPError as error:
        text = error.read().decode("utf-8", errors="replace")
        return False, f"HTTP {error.code}: {text}"
    except urllib.error.URLError as error:
        return False, f"network error: {error.reason}"
    except Exception as error:
        return False, str(error)

