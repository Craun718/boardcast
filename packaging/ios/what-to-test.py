#!/usr/bin/env python3
"""Set a TestFlight build's "What to Test" notes, once App Store Connect knows the build.

    WHAT_TO_TEST=... [WHAT_TO_TEST_ZH=...] BUILD_NUMBER=<CFBundleVersion> python3 packaging/ios/what-to-test.py

The notes go to the en-US localization and the Chinese ones (or the English, without them) to zh-Hans. The build
shows in the API some minutes after altool sent it; this asks every 30 s, for at most 45 minutes, and gives up
with a warning, the upload being done whatever happens here.

It signs its App Store Connect API token (ES256) with openssl, so it needs nothing but Python and openssl, and
takes the key as package.sh does: APPLE_API_KEY_P8 (base64 of the .p8), APPLE_API_KEY_ID, APPLE_API_ISSUER_ID.
Neither the key nor a token is ever printed; each token is masked in the GitHub log before it is used.
"""

import base64
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

APP_ID = "6837595045"
API = "https://api.appstoreconnect.apple.com/v1"
LIMIT = 4000  # whatsNew, in characters
POLL_SECONDS = 30
WAIT_SECONDS = 45 * 60
TOKEN_SECONDS = 15 * 60  # Apple takes at most 20 minutes


def b64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def der_to_raw(der, size=32):
    """An ECDSA signature as openssl writes it (DER SEQUENCE of r and s) to JWS's r || s."""
    def read_int(at):
        if der[at] != 0x02:
            raise ValueError("not a DER integer")
        length = der[at + 1]
        value = der[at + 2:at + 2 + length]
        return int.from_bytes(value, "big"), at + 2 + length

    if der[0] != 0x30:
        raise ValueError("not a DER sequence")
    at = 3 if der[1] & 0x80 else 2  # a P-256 signature is under 128 bytes, but allow the long form
    r, at = read_int(at)
    s, _ = read_int(at)
    return r.to_bytes(size, "big") + s.to_bytes(size, "big")


def claims(issuer, now):
    return {"iss": issuer, "iat": now, "exp": now + TOKEN_SECONDS, "aud": "appstoreconnect-v1"}


def signing_input(key_id, issuer, now):
    header = {"alg": "ES256", "kid": key_id, "typ": "JWT"}
    return b64url(json.dumps(header, separators=(",", ":")).encode()) + "." + \
        b64url(json.dumps(claims(issuer, now), separators=(",", ":")).encode())


def make_token(key_path, key_id, issuer, now=None):
    message = signing_input(key_id, issuer, int(now if now is not None else time.time()))
    der = subprocess.run(["openssl", "dgst", "-sha256", "-sign", key_path], input=message.encode(),
                         capture_output=True, check=True).stdout
    return message + "." + b64url(der_to_raw(der))


def clip(text):
    """The notes as App Store Connect takes them: trimmed, and cut to its limit."""
    text = text.strip()
    if len(text) > LIMIT:
        print(f"::warning::the notes are {len(text)} characters; App Store Connect takes {LIMIT}, so they are cut")
        text = text[:LIMIT - 1].rstrip() + "…"
    return text


def notes_by_locale(english, chinese):
    english = clip(english)
    chinese = clip(chinese) if chinese and chinese.strip() else english
    return {"en-US": english, "zh-Hans": chinese}


def builds_query(build_number):
    return "/builds?" + urllib.parse.urlencode(
        {"filter[app]": APP_ID, "filter[version]": build_number, "limit": "1"})


def patch_body(localization_id, notes):
    return {"data": {"type": "betaBuildLocalizations", "id": localization_id, "attributes": {"whatsNew": notes}}}


def post_body(build_id, locale, notes):
    return {"data": {"type": "betaBuildLocalizations",
                     "attributes": {"locale": locale, "whatsNew": notes},
                     "relationships": {"build": {"data": {"type": "builds", "id": build_id}}}}}


class Api:
    def __init__(self, key_path, key_id, issuer):
        self.key_path, self.key_id, self.issuer = key_path, key_id, issuer
        self.token, self.made = None, 0

    def bearer(self):
        if self.token is None or time.time() - self.made > TOKEN_SECONDS - 60:
            self.token, self.made = make_token(self.key_path, self.key_id, self.issuer), time.time()
            print(f"::add-mask::{self.token}", flush=True)
        return self.token

    def call(self, method, path, body=None):
        data = json.dumps(body).encode() if body is not None else None
        request = urllib.request.Request(API + path, data=data, method=method)
        request.add_header("Authorization", "Bearer " + self.bearer())
        if data is not None:
            request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            raise RuntimeError(f"{method} {path.split('?')[0]}: HTTP {error.code}: {error.read().decode(errors='replace')}")


def wait_for_build(api, build_number):
    start = time.time()
    while True:
        try:
            found = api.call("GET", builds_query(build_number))["data"]
            if found:
                build = found[0]
                print(f"build {build_number} is in App Store Connect ({build['attributes'].get('processingState')})")
                return build["id"]
        except (RuntimeError, urllib.error.URLError) as error:  # a passing failure; asked again
            print(f"asking for build {build_number}: {error}")
        waited = time.time() - start
        if waited > WAIT_SECONDS:
            return None
        print(f"build {build_number} not in App Store Connect yet ({int(waited // 60)} min); asking again in {POLL_SECONDS} s",
              flush=True)
        time.sleep(POLL_SECONDS)


def set_notes(api, build_id, notes):
    existing = {loc["attributes"]["locale"]: loc["id"]
                for loc in api.call("GET", f"/builds/{build_id}/betaBuildLocalizations?limit=50")["data"]}
    for locale, text in notes.items():
        if locale in existing:
            api.call("PATCH", f"/betaBuildLocalizations/{existing[locale]}", patch_body(existing[locale], text))
        else:
            api.call("POST", "/betaBuildLocalizations", post_body(build_id, locale, text))


def main():
    english = os.environ.get("WHAT_TO_TEST", "")
    if not english.strip():
        print("no notes to set")
        return 0
    build_number = os.environ["BUILD_NUMBER"]
    notes = notes_by_locale(english, os.environ.get("WHAT_TO_TEST_ZH", ""))
    with tempfile.TemporaryDirectory() as keys:
        key_path = os.path.join(keys, "key.p8")
        with open(os.open(key_path, os.O_WRONLY | os.O_CREAT, 0o600), "wb") as key:
            key.write(base64.b64decode(os.environ["APPLE_API_KEY_P8"]))
        api = Api(key_path, os.environ["APPLE_API_KEY_ID"], os.environ["APPLE_API_ISSUER_ID"])
        build_id = wait_for_build(api, build_number)
        if build_id is None:
            print(f"::warning::build {build_number} did not show in App Store Connect within {WAIT_SECONDS // 60} min; "
                  "its What to Test notes are NOT set (the upload itself went through)")
            return 0
        set_notes(api, build_id, notes)
    print(f"what to test set for build {build_number} ({', '.join(notes)})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
