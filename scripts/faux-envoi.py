"""Faux serveur d'envoi, pour les essais seulement. Il remet les mails dans les boîtes du serveur
local et n'envoie jamais rien sur internet.

Usage : faux-envoi.py dossier-de-travail port-tls port-starttls port-imap

Le début de l'adresse du destinataire choisit une panne :
  refuse-…  adresse refusée          occupe-…  refus passager
  coupe-…   connexion coupée juste après la remise
"""

import base64
import imaplib
import json
import pathlib
import socketserver
import ssl
import sys
import threading
import urllib.request

work = pathlib.Path(sys.argv[1])
tls_port, starttls_port, imap_port, oauth_port = map(int, sys.argv[2:6])
password = (work / "password").read_text().strip()
server_tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
server_tls.load_cert_chain(work / "ssl/tls.crt", work / "ssl/tls.key")
client_tls = ssl.create_default_context(cafile=str(work / "ca.pem"))
client_tls.verify_flags &= ~ssl.VERIFY_X509_STRICT
LIMIT = 4_000_000


def deliver(address, raw):
    if not address.endswith(".test"):
        raise ValueError("seules les adresses .test existent ici")
    with imaplib.IMAP4_SSL("localhost", imap_port, ssl_context=client_tls) as box:
        box.login(address, password)
        received = b"Received: from app by localhost; Sun, 20 Dec 2026 10:00:00 +0000\r\n"
        box.append("INBOX", None, None, received + raw)


def token_owner(token):
    """Adresse à qui le faux service de connexion a donné ce jeton."""
    asked = urllib.request.Request(f"http://127.0.0.1:{oauth_port}/introspect", data=f"token={token}".encode())
    with urllib.request.urlopen(asked, timeout=5) as answer:
        found = json.load(answer)
    return found.get("email") if found.get("active") else None


class Session(socketserver.StreamRequestHandler):
    timeout = 60

    def say(self, *lines):
        for index, line in enumerate(lines):
            mark = "-" if index + 1 < len(lines) else " "
            self.wfile.write(f"{line[:3]}{mark}{line[4:]}\r\n".encode())
        self.wfile.flush()

    def secure(self):
        self.request = server_tls.wrap_socket(self.request, server_side=True)
        self.setup()
        self.encrypted = True

    def handle(self):
        self.encrypted = False
        if self.server.server_address[1] == tls_port:
            self.secure()
        self.say("220 essai")
        user, to = None, []
        while line := self.rfile.readline():
            line = line.decode().strip()
            verb = line.upper()
            if verb.startswith("EHLO"):
                extra = "AUTH PLAIN LOGIN XOAUTH2" if self.encrypted else "STARTTLS"
                self.say("250 essai", f"250 SIZE {LIMIT}", f"250 {extra}")
            elif verb == "STARTTLS" and not self.encrypted:
                self.say("220 vas-y")
                self.secure()
            elif verb.startswith("AUTH PLAIN ") and self.encrypted:
                _, name, secret = base64.b64decode(line[11:]).decode().split("\0")
                user = name if secret == password else None
                self.say("235 ok" if user else "535 non")
            elif verb.startswith("AUTH XOAUTH2 ") and self.encrypted:
                fields = dict(
                    part.split("=", 1) for part in base64.b64decode(line[13:]).decode().split("\1") if "=" in part
                )
                name, token = fields.get("user"), fields.get("auth", "").removeprefix("Bearer ")
                user = name if name and token_owner(token) == name else None
                if user:
                    self.say("235 ok")
                else:
                    self.say("334 " + base64.b64encode(b'{"status":"401"}').decode())
                    self.rfile.readline()
                    self.say("535 jeton refuse")
            elif user is None and verb != "QUIT":
                self.say("530 identifie-toi")
            elif verb.startswith("MAIL FROM:"):
                to = []
                self.say("250 ok")
            elif verb.startswith("RCPT TO:<"):
                address = line[9:].split(">")[0]
                if address.startswith("refuse-"):
                    self.say("550 adresse inconnue")
                elif address.startswith("occupe-"):
                    self.say("451 plus tard")
                else:
                    to.append(address)
                    self.say("250 ok")
            elif verb == "DATA":
                self.say("354 vas-y")
                raw = b""
                while (part := self.rfile.readline()) != b".\r\n":
                    if not part:
                        return
                    raw += part[1:] if part.startswith(b".") else part
                for address in to:
                    deliver(address, raw)
                if any(address.startswith("coupe-") for address in to):
                    return
                self.say("250 parti")
            elif verb == "QUIT":
                self.say("221 salut")
                return
            else:
                self.say("500 inconnu")


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


servers = [Server(("127.0.0.1", port), Session) for port in (tls_port, starttls_port)]
for server in servers[1:]:
    threading.Thread(target=server.serve_forever, daemon=True).start()
servers[0].serve_forever()
