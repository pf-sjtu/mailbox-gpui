"""Execute exact IMAP command transcripts on a bounded TLS loopback listener."""

import json
from email.parser import BytesParser
from pathlib import Path
import socket
import ssl
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
sys.stderr.reconfigure(encoding="utf-8", errors="replace")

with open("sessions.json", encoding="utf-8") as script:
    sessions = json.load(script)

context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("server.pem", "server.key")
capabilities = "IMAP4rev1 UIDPLUS IDLE"


def perform_session(connection, steps):
    connection.sendall(f"* OK [CAPABILITY {capabilities}] fixture\r\n".encode())
    position = 0
    logged_in = False
    with connection.makefile("rb") as reader:
        for line in reader:
            tag, command = line.decode("ascii").rstrip("\r\n").split(" ", 1)
            if command == "LOGIN \"loopback@example.test\" \"fixture-only\"":
                assert not logged_in
                logged_in = True
                response, completion = "", f"OK [CAPABILITY {capabilities}] login"
                if steps and steps[0][0] == command:
                    _, response, completion = steps[0]
                    position += 1
            elif command == "CAPABILITY":
                response = f"* CAPABILITY {capabilities}\r\n"
                completion = "OK capabilities"
            elif command == "LOGOUT":
                assert position == len(steps), ("missing commands", position, steps)
                connection.sendall(f"* BYE closing\r\n{tag} OK logout\r\n".encode())
                break
            else:
                assert logged_in
                assert position < len(steps), ("extra command", command)
                expected, response, completion = steps[position]
                if expected == "IDLE":
                    assert command == expected, (command, expected)
                    position += 1
                    connection.sendall(b"+ idling\r\n")
                    Path("idle-ready").touch()
                    try:
                        done = reader.readline()
                    except (ssl.SSLEOFError, ConnectionResetError):
                        done = b""
                    if not done:
                        break
                    assert done == b"DONE\r\n"
                    connection.sendall(f"{tag} OK idle completed\r\n".encode())
                    continue
                if expected.startswith("APPEND "):
                    prefix, literal_length = command.rsplit(" {", 1)
                    assert prefix == expected and literal_length.endswith("}"), (command, expected)
                    length = int(literal_length[:-1])
                    assert 0 < length < 65536
                    connection.sendall(b"+ ready for literal\r\n")
                    literal = reader.read(length)
                    assert len(literal) == length and reader.read(2) == b"\r\n"
                    parsed = BytesParser().parsebytes(literal)
                    assert parsed["Subject"] == response
                    assert b"Draft content fixture" in literal
                    assert "receiver@example.test" in parsed["To"]
                    response = ""
                else:
                    assert command == expected, (command, expected)
                position += 1
            connection.sendall(f"{response}{tag} {completion}\r\n".encode())
    assert logged_in and position == len(steps), (position, steps)


with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(12)
    print(listener.getsockname()[1], flush=True)
    for transcript in sessions:
        raw, _ = listener.accept()
        with raw:
            raw.settimeout(8)
            with context.wrap_socket(raw, server_side=True) as connection:
                perform_session(connection, transcript)
