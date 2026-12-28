#!/usr/bin/env python3
"""Translates new texts of the interface with the `agy` command and adds them to the .po files.
Usage: translate.py [--drop <old text>]... [--model <name>] [<English text>]...
Only texts that a language does not have yet are translated; --drop removes one that the code
no longer uses. Texts with a context or a plural are written by hand.
The texts and the glossary go to the service behind `agy`. Read the result before a commit."""
import argparse
import json
import re
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LANG = ROOT / "apps/desktop/lang"
FILE = "LC_MESSAGES/medalcraft-desktop.po"
TIME_LIMIT = 600


def quoted(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def places(text):
    return sorted(re.findall(r"\{[^}]*\}", text))


def entry(text):
    """A plain entry: without a context before it and without a plural after it."""
    head = r"\n\nmsgid " + re.escape(quoted(text))
    return re.compile(head + r"\nmsgstr \"(?:[^\"\\\n]|\\.)*\"(?=\n|$)")


def ask(texts, codes, model):
    guide = (ROOT / "docs/translations.md").read_text("utf-8")
    guide = guide.split("## Rules", 1)[1].split("## Sources", 1)[0]
    prompt = f"""Translate the texts of the interface of MedalCraft, a program that records games.
Follow these rules and the glossary:
{guide}
Languages: {", ".join(codes)}.
Texts, as JSON: {json.dumps(texts, ensure_ascii=False)}
Do not use any tools. Answer with one JSON object and nothing else: each language code maps to
the list of its translations, in the order of the texts."""
    command = ["agy", "--sandbox", "--output-format", "text"]
    if model:
        command += ["--model", model]
    # An empty folder: the task needs nothing from this one.
    with tempfile.TemporaryDirectory() as empty:
        done = subprocess.run(
            [*command, "--print", prompt],
            cwd=empty,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=TIME_LIMIT,
        )
    if done.returncode:
        raise SystemExit(f"agy failed: {done.stderr.strip() or done.stdout.strip()}")
    start, end = done.stdout.find("{"), done.stdout.rfind("}")
    try:
        return json.loads(done.stdout[start : end + 1])
    except ValueError:
        raise SystemExit(f"agy did not answer with JSON:\n{done.stdout}") from None


def check(answer, texts, codes):
    for code in codes:
        got = answer.get(code)
        if not isinstance(got, list) or len(got) != len(texts):
            raise SystemExit(f"{code}: not one translation for each text")
        for text, new in zip(texts, got):
            if not isinstance(new, str) or not new.strip() or places(new) != places(text):
                raise SystemExit(f"{code}: a wrong translation of {text!r}: {new!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("texts", nargs="*")
    parser.add_argument("--drop", action="append", default=[])
    parser.add_argument("--model")
    args = parser.parse_args()
    files = {p.parent.parent.name: p for p in sorted(LANG.glob(f"*/{FILE}"))}
    catalogs = {code: p.read_text("utf-8") for code, p in files.items()}
    for text in args.drop:
        for code in catalogs:
            catalogs[code] = entry(text).sub("", catalogs[code])
    texts = list(dict.fromkeys(args.texts))
    lacking = {c: [t for t in texts if not entry(t).search(catalogs[c])] for c in catalogs}
    lacking = {c: missing for c, missing in lacking.items() if missing}
    if lacking:
        wanted = [t for t in texts if any(t in m for m in lacking.values())]
        answer = ask(wanted, list(lacking), args.model)
        check(answer, wanted, lacking)
        for code, missing in lacking.items():
            for text, new in zip(wanted, answer[code]):
                if text in missing:
                    added = f"\n\nmsgid {quoted(text)}\nmsgstr {quoted(new)}\n"
                    catalogs[code] = catalogs[code].rstrip("\n") + added
                    print(f"{code}: {new}")
    # Only now, so that a bad answer changes nothing.
    for code, path in files.items():
        path.write_text(catalogs[code], "utf-8", newline="\n")


if __name__ == "__main__":
    main()
