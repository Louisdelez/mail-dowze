"""Faux service de connexion (comme Google), pour essayer la connexion par la page sans compte.

HTTPS : page de connexion et jetons, pour l'app. HTTP : contrôle des jetons, pour les faux serveurs.
La page ne demande rien : elle renvoie tout de suite au navigateur l'adresse passée en
« essai_adresse ». Le jeton durable « revoque » est toujours refusé.
"""

import base64
import hashlib
import http.server
import json
import pathlib
import secrets
import ssl
import sys
import threading
import time
import urllib.parse

work = pathlib.Path(sys.argv[1])
https_port, http_port = int(sys.argv[2]), int(sys.argv[3])
codes, tokens, durables = {}, {}, {}
lock = threading.Lock()


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def issue(email):
    token = "jeton-" + secrets.token_hex(8)
    tokens[token] = (email, time.time() + 3600)
    return token


class Page(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, code, body, headers=()):
        data = json.dumps(body).encode()
        self.send_response(code)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        q = dict(urllib.parse.parse_qsl(url.query))
        if url.path != "/o/oauth2/v2/auth" or q.get("code_challenge_method") != "S256":
            return self.reply(404, {})
        code = secrets.token_hex(8)
        with lock:
            codes[code] = q
        back = q["redirect_uri"] + "?" + urllib.parse.urlencode({"code": code, "state": q["state"]})
        self.reply(302, {}, [("Location", back)])

    def do_POST(self):
        size = int(self.headers.get("Content-Length", 0))
        f = dict(urllib.parse.parse_qsl(self.rfile.read(size).decode()))
        with lock:
            if self.path == "/introspect":
                email, until = tokens.get(f.get("token"), (None, 0))
                active = email is not None and until > time.time()
                return self.reply(200, {"active": active, "email": email} if active else {"active": False})
            if self.path != "/token" or f.get("client_id") != "essai":
                return self.reply(401, {"error": "invalid_client"})
            if f.get("grant_type") == "authorization_code":
                q = codes.pop(f.get("code"), None)
                proof = b64(hashlib.sha256(f.get("code_verifier", "").encode()).digest())
                if not q or proof != q["code_challenge"] or f.get("redirect_uri") != q["redirect_uri"]:
                    return self.reply(400, {"error": "invalid_grant"})
                email = q["essai_adresse"]
                durable = "durable-" + secrets.token_hex(8)
                durables[durable] = email
                identity = ".".join([b64(b'{"alg":"none"}'), b64(json.dumps({"email": email}).encode()), ""])
                return self.reply(200, {"access_token": issue(email), "refresh_token": durable,
                                        "expires_in": 3600, "id_token": identity})
            email = durables.get(f.get("refresh_token"))
            if f.get("grant_type") != "refresh_token" or not email:
                return self.reply(400, {"error": "invalid_grant"})
            return self.reply(200, {"access_token": issue(email), "expires_in": 3600})


secure = http.server.ThreadingHTTPServer(("127.0.0.1", https_port), Page)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(work / "ssl/tls.crt", work / "ssl/tls.key")
secure.socket = context.wrap_socket(secure.socket, server_side=True)
threading.Thread(target=secure.serve_forever, daemon=True).start()
http.server.ThreadingHTTPServer(("0.0.0.0", http_port), Page).serve_forever()
