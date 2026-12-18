"""evermore: proves the runtime's soeclient runs and checks a room's TLS certificate names the room's host.

Usage: <runtime python> packaging/smoke_soeclient.py <path to soeclient>
Run by packaging/smoke.py with the runtime's own Python, which has `cryptography`. A throwaway CA made here signs two
certificates for a TLS server on 127.0.0.1: one naming the host the client dials, one naming another host. The client
must accept the first and refuse the second. The client skips TLS checks for "localhost" and "127.0.0.1" (it compares
case-sensitively), so it dials "LOCALHOST": the same host for every resolver, but checked. "127.1" would do on macOS and
Linux, but Windows does not resolve it. Nothing outside a temp folder is read or trusted.

It also proves the password never reaches the room's chat: against a fake room on 127.0.0.1, a
`/pallago-password` line sent when the client asked for no password is dropped, while a plain line after it is said.
"""
import datetime
import json
import os
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

HOST = "LOCALHOST"
READY = "use /connect"  # the client prints it once its main loop runs
REFUSED = "TLS handshake failed"  # the client's own words when it drops the connection during the handshake
SECRET, CHAT = "not-for-the-room", "pallago smoke chat"


def name(cn: str) -> x509.Name:
    return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, cn)])


def certificate(subject: str, issuer: str, key, signer, ca: bool, dns: str | None = None) -> x509.Certificate:
    now = datetime.datetime.now(datetime.timezone.utc)
    builder = (x509.CertificateBuilder().subject_name(name(subject)).issuer_name(name(issuer))
               .public_key(key.public_key()).serial_number(x509.random_serial_number())
               .not_valid_before(now - datetime.timedelta(minutes=5)).not_valid_after(now + datetime.timedelta(days=1))
               .add_extension(x509.BasicConstraints(ca=ca, path_length=None), critical=True))
    if dns:
        builder = builder.add_extension(x509.SubjectAlternativeName([x509.DNSName(dns)]), critical=False)
    return builder.sign(signer, hashes.SHA256())


def pem(cert) -> bytes:
    return cert.public_bytes(serialization.Encoding.PEM)


def serve_once(context: ssl.SSLContext, listener: socket.socket, result: dict) -> None:
    """Accepts one connection: records whether the TLS handshake passed and, if so, the request's first line."""
    try:
        conn, _ = listener.accept()
    except OSError as e:
        result["error"] = f"no connection: {e}"
        return
    conn.settimeout(10)
    try:
        with context.wrap_socket(conn, server_side=True) as tls:
            result["handshake"] = True
            result["request"] = tls.recv(4096).split(b"\r\n", 1)[0].decode("latin-1")
    except (ssl.SSLError, OSError) as e:
        result["handshake"] = False
        result["error"] = str(e)


def attempt(client: Path, work: Path, env: dict, cert_file: Path, key_file: Path) -> dict:
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert_file, key_file)
    listener = socket.create_server(("127.0.0.1", 0))
    listener.settimeout(20)
    port = listener.getsockname()[1]
    result: dict = {}
    server = threading.Thread(target=serve_once, args=(context, listener, result))
    server.start()
    with tempfile.TemporaryFile() as out:  # a file, not a pipe: nothing reads it until the end
        proc = subprocess.Popen([str(client)], cwd=work, env=env, stdin=subprocess.PIPE, stdout=out,
                                stderr=subprocess.STDOUT)
        try:
            proc.stdin.write(f"/connect wss://{HOST}:{port}\n".encode())
            proc.stdin.flush()
            server.join(25)
        finally:
            proc.kill()  # by its own handle; its stdin stays open until it is gone
            proc.wait(10)
            listener.close()
        out.seek(0)
        result["output"] = out.read().decode("utf-8", "replace")[-2000:]
    return result


def chat(client: Path, work: Path, env: dict) -> dict:
    """Connects the client to a fake room, sends a /pallago-password line, then plain lines until one is said."""
    from websockets.exceptions import ConnectionClosed  # Archipelago's own dependency, in the runtime
    from websockets.sync.server import serve

    messages: list[str] = []
    said = threading.Event()
    version = {"major": 0, "minor": 6, "build": 0, "class": "Version"}

    def room(ws) -> None:
        ws.send(json.dumps([{"cmd": "RoomInfo", "time": time.time(), "version": version,
                             "generator_version": version, "seed_name": "smoke", "games": [], "password": False}]))
        try:
            for message in ws:
                messages.append(str(message))
                if '"Say"' in str(message):
                    said.set()
        except ConnectionClosed:  # the client is killed, not closed
            pass

    with serve(room, "127.0.0.1", 0) as server, tempfile.TemporaryFile() as out:
        port = server.socket.getsockname()[1]
        threading.Thread(target=server.serve_forever, daemon=True).start()
        proc = subprocess.Popen([str(client)], cwd=work, env=env, stdin=subprocess.PIPE, stdout=out,
                                stderr=subprocess.STDOUT)
        try:
            proc.stdin.write(f"/connect ws://127.0.0.1:{port}\n/pallago-password {SECRET}\n".encode())
            proc.stdin.flush()
            # The client says nothing before the room's info arrives, so keep sending until a line is said.
            deadline = time.monotonic() + 25
            while not said.wait(0.5) and time.monotonic() < deadline:
                proc.stdin.write(f"{CHAT}\n".encode())
                proc.stdin.flush()
        finally:
            proc.kill()  # by its own handle; its stdin stays open until it is gone
            proc.wait(10)
            server.shutdown()
        out.seek(0)
        return {"said": said.is_set(), "messages": messages, "output": out.read().decode("utf-8", "replace")[-2000:]}


def fail(msg: str, result: dict | None = None) -> None:
    print(f"smoke_soeclient: FAIL: {msg}", file=sys.stderr)
    if result:
        print(result, file=sys.stderr)
    sys.exit(1)


def main() -> None:
    built = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="pallago-soeclient-") as tmp:
        tmp = Path(tmp)
        program, work = tmp / "bin" / built.name, tmp / "work"
        program.parent.mkdir()
        work.mkdir()
        home = tmp / "home"  # the client caches room data under the user's folders; keep it in the temp folder
        home.mkdir()
        env = {**os.environ, "HOME": str(home), "XDG_CACHE_HOME": str(home / ".cache")}
        shutil.copy2(built, program)  # beside a cacert.pem holding only the throwaway CA

        ca_key = ec.generate_private_key(ec.SECP256R1())
        ca = certificate("pallago test CA", "pallago test CA", ca_key, ca_key, ca=True)
        (program.parent / "cacert.pem").write_bytes(pem(ca))
        cases = {}
        for label, dns in (("right", HOST), ("wrong", "not-this-host.invalid")):
            key = ec.generate_private_key(ec.SECP256R1())
            (tmp / f"{label}.pem").write_bytes(pem(certificate(dns, "pallago test CA", key, ca_key, ca=False, dns=dns)))
            (tmp / f"{label}.key").write_bytes(key.private_bytes(serialization.Encoding.PEM,
                                                                 serialization.PrivateFormat.PKCS8,
                                                                 serialization.NoEncryption()))
            cases[label] = attempt(program, work, env, tmp / f"{label}.pem", tmp / f"{label}.key")

        right, wrong = cases["right"], cases["wrong"]
        if READY not in right.get("output", ""):
            fail("the client did not start", right)
        if not (right.get("handshake") and right.get("request", "").startswith("GET ")):
            fail(f"the client refused a certificate naming {HOST}", right)
        if wrong.get("handshake") is not False or "request" in wrong:
            fail("the client accepted a certificate naming another host", wrong)
        # A stall must not pass for a refusal: the handshake ended (not timed out) and the client says it failed.
        if "timed out" in wrong.get("error", "") or "no connection" in wrong.get("error", "") \
                or REFUSED not in wrong.get("output", ""):
            fail("the client did not refuse the certificate naming another host", wrong)
        if not (work / "uuid").exists():
            fail("the client did not write uuid into its working directory", right)

        room = chat(program, work, env)
        says = [json.loads(m)[0].get("text") for m in room["messages"] if '"Say"' in m]
        if not room["said"] or set(says) != {CHAT}:
            fail("the client did not say a plain line to the fake room", room)
        if any(SECRET in m for m in room["messages"]) or SECRET in room["output"]:
            fail("the client sent or printed a /pallago-password line it had not asked for", room)
    print(f"smoke_soeclient ok: runs, accepts a certificate for {HOST}, refuses one for another host, "
          "keeps an unasked password out of the room")


if __name__ == "__main__":
    main()
