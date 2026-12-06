## ADDED Requirements

### Requirement: Lossless Multi-Charset Header and Body Decoding
The backend MIME/charset decoder SHALL resolve declared character sets via `encoding_rs::Encoding::for_label` covering `GB18030`, `GBK`, `Big5`, `ISO-2022-JP`, `Shift_JIS`, `EUC-KR`, and `Windows-1252`, replacing UTF-8-only lossy fallbacks.

#### Scenario: CJK and legacy Windows encodings decode cleanly
- **WHEN** `decode_with_charset` receives bytes labeled `gb18030`, `gbk`, `big5`, `shift_jis`, `iso-2022-jp`, `euc-kr`, or `windows-1252`
- **THEN** the decoder returns the accurate Unicode string decoded by `encoding_rs` without replacement artifacts on valid byte sequences

### Requirement: POP3 TOP Envelope Decoding and Date Epoch Parsing
POP3 envelope parsing SHALL support header retrieval via `TOP <msg> 0`, decode RFC 2047 encoded-word `Subject` and `From` headers across non-UTF-8 charsets, and parse RFC 2822 `Date` headers into `date_epoch` timestamps.

#### Scenario: POP3 message with RFC 2047 GB18030 subject and RFC 2822 Date
- **WHEN** a POP3 envelope contains an RFC 2047 `=?GB18030?B?...?=` subject and a valid RFC 2822 `Date` header
- **THEN** the decoded envelope contains the lossless UTF-8 subject and the accurate Unix epoch seconds in `date_epoch`
