#!/usr/bin/env python3
"""Hand a TestFlight build to external testers: add it to the external groups and submit it for Beta App Review.

    BUILD_NUMBER=<CFBundleVersion> [EXTERNAL_GROUPS="Name, Other"] python3 packaging/ios/testflight-external.py
    python3 packaging/ios/testflight-external.py --check

With --check it changes nothing: it says whether the app is ready for external testing (the external groups, the
Beta App Review contact details and the beta description and feedback address Apple asks for) and exits 1 when not.

Otherwise it waits until App Store Connect has processed the build (VALID, at most 90 minutes), adds it to every
external group (or only those named in EXTERNAL_GROUPS), and submits it for Beta App Review. A build of a version
Apple has already reviewed may need no review: Apple then answers that it is not needed, and that is fine.
Testers get the build once Apple approves it, usually within a day or two; nothing here waits for that.

It reuses what-to-test.py's token and request code, so it takes the same key: APPLE_API_KEY_P8 (base64 of the
.p8), APPLE_API_KEY_ID and APPLE_API_ISSUER_ID. Neither the key nor a token is ever printed.
"""

import base64
import importlib.util
import os
import sys
import tempfile
import time
import urllib.error

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("what_to_test", os.path.join(HERE, "what-to-test.py"))
wtt = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(wtt)

APP_ID = wtt.APP_ID
POLL_SECONDS = 60
PROCESS_SECONDS = 90 * 60
REVIEW_FIELDS = ("contactFirstName", "contactLastName", "contactPhone", "contactEmail")


def external_groups(api, wanted=None):
    """The app's external beta groups, or those of them named in `wanted` (names, compared without case)."""
    groups = api.call("GET", f"/apps/{APP_ID}/betaGroups?limit=200")["data"]
    external = [g for g in groups if not g["attributes"].get("isInternalGroup")]
    if wanted:
        names = {n.strip().casefold() for n in wanted.split(",") if n.strip()}
        external = [g for g in external if g["attributes"]["name"].casefold() in names]
    return external


def readiness(api, wanted=None):
    """What still stops a build from going to external testers, as lines for a person to act on."""
    missing = []
    if not external_groups(api, wanted):
        missing.append("no external tester group" + (f" named {wanted}" if wanted else "") +
                       ": add one in App Store Connect › TestFlight › External Testing")
    detail = api.call("GET", f"/apps/{APP_ID}/betaAppReviewDetail")["data"]["attributes"]
    empty = [f for f in REVIEW_FIELDS if not (detail.get(f) or "").strip()]
    if empty:
        missing.append("Beta App Review contact details are missing (" + ", ".join(empty) +
                       "): fill them in App Store Connect › TestFlight › Test Information")
    localizations = api.call("GET", f"/apps/{APP_ID}/betaAppLocalizations?limit=50")["data"]
    if not any((l["attributes"].get("description") or "").strip() and (l["attributes"].get("feedbackEmail") or "").strip()
               for l in localizations):
        missing.append("the beta app description or feedback email is missing: "
                       "fill them in App Store Connect › TestFlight › Test Information")
    return missing


def wait_until_valid(api, build_number):
    start = time.time()
    while True:
        try:
            found = api.call("GET", wtt.builds_query(build_number))["data"]
            if found:
                state = found[0]["attributes"].get("processingState")
                if state == "VALID":
                    return found[0]["id"]
                if state in ("FAILED", "INVALID"):
                    raise SystemExit(f"::error::build {build_number} is {state} in App Store Connect")
                print(f"build {build_number} is {state}", flush=True)
            else:
                print(f"build {build_number} not in App Store Connect yet", flush=True)
        except (RuntimeError, urllib.error.URLError) as error:
            print(f"asking for build {build_number}: {error}", flush=True)
        if time.time() - start > PROCESS_SECONDS:
            return None
        time.sleep(POLL_SECONDS)


def add_to_groups(api, build_id, groups):
    for group in groups:
        api.call("POST", f"/betaGroups/{group['id']}/relationships/builds",
                 {"data": [{"type": "builds", "id": build_id}]})
        print(f"added to external group {group['attributes']['name']}")


def submit(api, build_id):
    body = {"data": {"type": "betaAppReviewSubmissions",
                     "relationships": {"build": {"data": {"type": "builds", "id": build_id}}}}}
    try:
        api.call("POST", "/betaAppReviewSubmissions", body)
        print("submitted for Beta App Review")
    except RuntimeError as error:
        text = str(error)
        # A build whose version Apple reviewed already, or one already submitted, is answered with a 409/422.
        if "HTTP 409" in text or "HTTP 422" in text:
            print(f"Beta App Review submission not made: {text}")
        else:
            raise


def main(argv):
    check = "--check" in argv
    wanted = os.environ.get("EXTERNAL_GROUPS", "").strip() or None
    with tempfile.TemporaryDirectory() as keys:
        key_path = os.path.join(keys, "key.p8")
        with open(os.open(key_path, os.O_WRONLY | os.O_CREAT, 0o600), "wb") as key:
            key.write(base64.b64decode(os.environ["APPLE_API_KEY_P8"]))
        api = wtt.Api(key_path, os.environ["APPLE_API_KEY_ID"], os.environ["APPLE_API_ISSUER_ID"])
        missing = readiness(api, wanted)
        for line in missing:
            print(f"::warning::{line}")
        if check:
            groups = external_groups(api, wanted)
            print("external groups: " + (", ".join(g["attributes"]["name"] for g in groups) or "none"))
            print("ready for external testing" if not missing else "NOT ready for external testing")
            return 1 if missing else 0
        if missing:
            print("::error::the build was uploaded, but cannot go to external testers until the above is fixed")
            return 1
        build_number = os.environ["BUILD_NUMBER"]
        build_id = wait_until_valid(api, build_number)
        if build_id is None:
            print(f"::error::build {build_number} was not processed within {PROCESS_SECONDS // 60} min; "
                  "add it to the external group by hand in App Store Connect")
            return 1
        add_to_groups(api, build_id, external_groups(api, wanted))
        submit(api, build_id)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
