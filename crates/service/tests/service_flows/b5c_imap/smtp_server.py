"""Validate the SMTP envelope and delivered message on a bounded TLS loopback."""
import base64
import json
import socket
import ssl
from email import policy
from email.parser import BytesParser
from pathlib import Path


def serve(tls):
    with tls.makefile("rb") as reader:
        tls.sendall(b"220 fixture SMTP ready\r\n")
        assert reader.readline().startswith(b"EHLO ")
        tls.sendall(b"250-fixture\r\n250-AUTH PLAIN\r\n250 8BITMIME\r\n")
        auth = reader.readline().split()
        assert auth[:2] == [b"AUTH", b"PLAIN"], auth
        if len(auth) == 2:
            tls.sendall(b"334 \r\n")
            auth.append(reader.readline().strip())
        assert base64.b64decode(auth[2]) == b"\0smtp-fixture\0smtp-pass"
        tls.sendall(b"235 2.7.0 authenticated\r\n")
        assert reader.readline().startswith(b"MAIL FROM:<loopback@example.test>")
        tls.sendall(b"250 2.1.0 sender OK\r\n")
        assert reader.readline().startswith(b"RCPT TO:<receiver@example.test>")
        tls.sendall(b"250 2.1.5 recipient OK\r\n")
        assert reader.readline().strip() == b"DATA"
        tls.sendall(b"354 end with dot\r\n")
        lines = []
        for line in iter(reader.readline, b""):
            if line == b".\r\n":
                break
            lines.append(line[1:] if line.startswith(b"..") else line)
        else:
            raise AssertionError("SMTP DATA did not terminate")
        message = BytesParser(policy=policy.default).parsebytes(b"".join(lines))
        assert message["Subject"] == "SMTP loopback send"
        assert message["To"].addresses[0].addr_spec == "receiver@example.test"
        assert message.get_body().get_content().strip() == "SMTP fixture body"
        attachment, = message.iter_attachments()
        assert attachment.get_filename() == "evidence.txt"
        assert attachment.get_payload(decode=True) == b"SMTP attachment payload"
        Path("smtp-message-id.txt").write_text(str(message["Message-ID"]), encoding="ascii")
        tls.sendall(b"250 2.0.0 queued\r\n")
        command = reader.readline().strip()
        if command == b"QUIT":
            tls.sendall(b"221 2.0.0 goodbye\r\n")
        else:
            assert command == b"", command


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("server.pem", "server.key")
with socket.create_server(("127.0.0.1", 0)) as server:
    server.settimeout(12)
    print(server.getsockname()[1], flush=True)
    for mode in json.loads(Path("sessions.json").read_text(encoding="utf-8")):
        conn, _ = server.accept()
        with conn:
            conn.settimeout(8)
            if mode == "reject_probe":
                try:
                    with context.wrap_socket(conn, server_side=True) as tls:
                        assert tls.recv(1) == b"", "untrusted certificate accepted"
                except (ssl.SSLError, ConnectionAbortedError, ConnectionResetError):
                    pass
            else:
                with context.wrap_socket(conn, server_side=True) as tls:
                    serve(tls)
