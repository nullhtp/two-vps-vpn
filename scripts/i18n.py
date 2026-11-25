"""Desktop language preference and translation of application-owned messages."""

import json
import locale
import os
import re
import subprocess
import sys

from ru import MESSAGES

LANGUAGES = ("ru", "en")
_language = "en"


def current():
    return _language


def system_language():
    for key in ("LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"):
        value = os.environ.get(key)
        if value:
            return language_code(value)
    if sys.platform == "win32":
        import ctypes

        lang_id = ctypes.windll.kernel32.GetUserDefaultUILanguage()
        return language_code(locale.windows_locale.get(lang_id, "en"))
    if sys.platform == "darwin":
        try:
            result = subprocess.run(
                ["/usr/bin/defaults", "read", "-g", "AppleLanguages"],
                capture_output=True,
                text=True,
                timeout=2,
                check=True,
            )
        except (OSError, subprocess.SubprocessError):
            pass
        else:
            preferred = re.search(r'[(]\s*"?([a-zA-Z_-]+)', result.stdout)
            if preferred:
                return language_code(preferred[1])
    try:
        return language_code(locale.getlocale()[0] or "en")
    except ValueError:
        return "en"


def language_code(value):
    primary = value.casefold().split(":")[0].split(".")[0].replace("-", "_").split("_")[0]
    return primary if primary in LANGUAGES else "en"


def configure(root):
    global _language
    try:
        saved = json.loads((root / "language.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        saved = None
    _language = saved if saved in LANGUAGES else system_language()


def save_language(root, language):
    from controller import prepare_state
    from profiles import private

    if language not in LANGUAGES:
        raise ValueError("Unsupported language")
    prepare_state(root)
    private(root / "language.json", json.dumps(language) + "\n")
    global _language
    _language = language


def search_terms(*messages):
    return " ".join(word for msg in messages for word in (msg, MESSAGES.get(msg, "")))


def tr(message):
    return MESSAGES.get(message, message) if _language == "ru" else message
