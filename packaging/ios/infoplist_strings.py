"""The app's InfoPlist.strings: the `quick-action-` messages of crates/ui/i18n/*.ftl that Info.plist names as the
Home Screen's quick action titles, written as <language>.lproj/InfoPlist.strings into the app bundle given, keyed by
the message id that Info.plist.in uses as each title. English stands in for any a language lacks, as in the app.

Usage: python3 -I infoplist_strings.py <root of the checkout> <Alcyo.app>

`cargo test -p alcyo-ui i18n` checks that each is one plain line, in every language, and that every title
Info.plist.in names is one of them.
"""

import pathlib
import re
import sys

# The app's language codes (LANGUAGES in crates/ui/src/i18n.rs) are iOS's own.
LANGUAGES = ["en", "zh-Hans", "zh-Hant", "ja", "ko", "es", "fr", "de", "pt", "ru", "it"]


def messages(path):
    found = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.startswith("quick-action-"):
            continue
        key, sep, text = line.partition(" = ")
        if not sep or not text.strip() or "{" in text:
            sys.exit(f"{path}: {line!r}: a quick action's title is one plain line, `quick-action-id = text`")
        found[key.strip()] = text.strip()
    return found


def quoted(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    root, app = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    i18n = root / "crates/ui/i18n"
    plist = (root / "packaging/ios/Info.plist.in").read_text(encoding="utf-8")
    titles = re.findall(r"<key>UIApplicationShortcutItemTitle</key>\s*<string>([^<]+)</string>", plist)
    english = messages(i18n / "en.ftl")
    missing = [t for t in titles if t not in english]
    if missing:
        sys.exit(f"Info.plist.in names quick action titles en.ftl lacks: {missing}")
    for code in LANGUAGES:
        own = messages(i18n / f"{code}.ftl")
        lines = [f"{quoted(key)} = {quoted(own.get(key, english[key]))};" for key in titles]
        folder = app / f"{code}.lproj"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "InfoPlist.strings").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"InfoPlist.strings: {len(titles)} quick action titles in {len(LANGUAGES)} languages")


main()
