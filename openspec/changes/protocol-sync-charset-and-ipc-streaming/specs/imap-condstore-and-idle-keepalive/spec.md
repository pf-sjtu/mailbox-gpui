## ADDED Requirements

### Requirement: IMAP IDLE Fixed Renewal Deadline and TCP Keepalive
The IMAP IDLE monitor SHALL compute `renew_deadline = Instant::now() + IDLE_RENEW_INTERVAL` (`10` minutes) outside the receive/watchdog loop so incoming responses or local ticks never drift or extend the IDLE renewal deadline. IMAP TCP connections SHALL enable OS TCP keepalives (`60s` idle time, `15s` probe interval) via safe `socket2::SockRef` and reuse a cached `TlsConnector`.

#### Scenario: Incoming frames do not reset IDLE renewal deadline
- **WHEN** an IDLE wait loop receives watchdog ticks or status frames before `IDLE_RENEW_INTERVAL` elapses
- **THEN** `renew_deadline` remains fixed relative to when IDLE entered wait state and forces renewal at the 10-minute boundary

#### Scenario: IMAP TCP socket configures safe keepalive and reuses TLS connector
- **WHEN** `ImapClient` establishes a TCP or TLS IMAP connection
- **THEN** safe `socket2::SockRef::from(&tcp)` applies `TcpKeepalive` (`60s` time, `15s` interval) without `unsafe` code and reuses a shared `TlsConnector`

### Requirement: Single-Pass CONDSTORE and Fallback Flag Synchronization
When the selected mailbox advertises a positive `highest_modseq` (`CONDSTORE`/`QRESYNC` active), folder sync SHALL execute `UID SEARCH ALL` to reconcile remote deletions and a single-pass `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)` query for changed flags. When `CONDSTORE` is unavailable or `highest_modseq` is absent/zero, folder sync SHALL execute a single-pass `UID FETCH 1:* (UID FLAGS)` batch instead of two flag-fetch passes, and SHALL never fall back to plain `EXPUNGE` when `UIDPLUS` is unavailable.

#### Scenario: CONDSTORE enabled with valid highest_modseq
- **WHEN** `EXAMINE` returns `highest_modseq > 0` and local state tracks the folder's modseq
- **THEN** sync fetches existing UIDs via `UID SEARCH ALL` and fetches only modified flags via `UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)`

#### Scenario: CONDSTORE unavailable or uninitialized
- **WHEN** `highest_modseq` is `None` or `0`
- **THEN** sync executes a single `UID FETCH 1:* (UID FLAGS)` pass and does not perform duplicate flag scans

### Requirement: Manual Sync Protocol Dispatch and Proxy Tunnel Completeness
`sync_now` SHALL dispatch `Pop3Smtp` and `Jmap` accounts to their respective protocol sync flows and SHALL return a structured `PROTOCOL_NOT_IMPLEMENTED` error for unsupported Graph endpoints rather than falling through to IMAP. `ManageSieveClient` and `SmtpClient` SHALL support `AccountProxyConfig` tunnel connections.

#### Scenario: POP3 and JMAP manual sync dispatch
- **WHEN** `sync_now` is invoked for a `Pop3Smtp` or `Jmap` account
- **THEN** the runtime executes the POP3 or JMAP synchronization pipeline instead of treating the account as IMAP

#### Scenario: ManageSieve and SMTP honor proxy configuration
- **WHEN** an account configures an `AccountProxyConfig`
- **THEN** `ManageSieveClient` and `SmtpClient` route network connections through the configured proxy tunnel
