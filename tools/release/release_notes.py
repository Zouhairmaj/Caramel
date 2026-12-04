#!/usr/bin/env python3
"""Notes de version bilingues (EN + FR) de Caramel.

Sous-commandes :
  draft  <version> [--since <ref>] [--channel beta|stable] [--refresh] [--force] [--no-ai] [--from-json <file>]
  render <version> --github | --changelog | --json [--file <path>]

Le fichier source unique est release-notes/<version>.md (balises <!-- lang: en --> et <!-- lang: fr -->).
Il sert à la fois pour :
  - la release GitHub (--github)
  - le CHANGELOG.md racine (--changelog)
  - la page caramel.video/changelog (--json ou lecture directe de release-notes/*.md)
"""

import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.error
import urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
NOTES_DIR = os.path.join(ROOT, "release-notes")
PROMPT_PATH = os.path.join(os.path.dirname(__file__), "notes-prompt.md")
REPO_SLUG = "Zouhairmaj/caramel"

SECTIONS = {
    "en": [("new", "New"), ("improved", "Improved"), ("fixed", "Fixed")],
    "fr": [("new", "Nouveautés"), ("improved", "Améliorations"), ("fixed", "Corrections")],
}

# Mots techniques internes bannis des notes utilisateur
FORBIDDEN_TERMS = (
    "caramel-core",
    "caramel-db",
    "caramel-probe",
    "caramel-scanner",
    "caramel-streamer",
    "caramel-server",
    "semantic-release",
    "coderabbit",
    "sqlx",
    "axum",
    "tokio",
    "Cargo.toml",
    "Cargo.lock",
    "merge-guard",
)

FILE_OVERRIDE = None


def log(msg):
    sys.stderr.write(f"[release_notes] {msg}\n")


def git(*args):
    res = subprocess.run(
        ["git", *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    return res.returncode, res.stdout.strip()


def previous_tag(version):
    is_beta = "-beta." in version
    code, out = git("tag", "--list", "v*", "--sort=-creatordate")
    if code != 0 or not out:
        return None
    for tag in out.splitlines():
        tag_ver = tag.lstrip("v")
        if tag_ver == version:
            continue
        if not is_beta and "-beta." in tag_ver:
            continue
        return tag
    return None


def commits(since):
    rev_range = f"{since}..HEAD" if since else "HEAD"
    fmt = "%h%x1f%s%x1f%b%x1e"
    code, out = git("log", "--no-merges", f"--pretty=format:{fmt}", rev_range)
    if code != 0 or not out:
        return []
    result = []
    for raw in out.split("\x1e"):
        raw = raw.strip()
        if not raw:
            continue
        parts = raw.split("\x1f")
        if len(parts) < 2:
            continue
        h = parts[0].strip()
        subject = parts[1].strip()
        body = parts[2].strip() if len(parts) > 2 else ""
        if "[skip release]" in subject or subject.startswith("chore(release):"):
            continue
        m = re.match(r"^([a-z]+)(?:\(([^)]+)\))?(!)?:\s*(.+)$", subject)
        ctype = m.group(1) if m else "other"
        scope = m.group(2) if m else ""
        breaking = bool(m and m.group(3)) or "BREAKING CHANGE" in body
        desc = m.group(4) if m else subject
        result.append(
            {
                "hash": h,
                "type": ctype,
                "scope": scope or "",
                "breaking": breaking,
                "subject": subject,
                "desc": desc,
                "body": body,
            }
        )
    return result


def user_commits(all_commits):
    return [c for c in all_commits if c["type"] in ("feat", "fix", "perf", "revert") or c["breaking"]]


def build_prompt(version, channel, items):
    base = open(PROMPT_PATH, encoding="utf-8").read().strip()
    lines = [
        base,
        "",
        f"## Version à documenter",
        f"- Version : `{version}`",
        f"- Canal : `{channel or ('beta' if '-beta.' in version else 'stable')}`",
        "",
        "## Commits inclus",
    ]
    for c in items:
        line = f"- `{c['hash']}` — {c['subject']}"
        if c["body"]:
            compact_body = " ".join(c["body"].splitlines())[:240]
            line += f" | {compact_body}"
        lines.append(line)
    return "\n".join(lines)


def extract_json(text):
    text = text.strip()
    m = re.search(r"```(?:json)?\s*([\s\S]*?)```", text)
    if m:
        text = m.group(1).strip()
    start = text.find("{")
    end = text.rfind("}")
    if start >= 0 and end > start:
        text = text[start : end + 1]
    return json.loads(text)


def call_claude_cli(prompt):
    if not shutil.which("claude"):
        return None
    try:
        res = subprocess.run(
            ["claude", "-p", "--output-format", "json", "--tools", ""],
            input=prompt,
            capture_output=True,
            text=True,
            timeout=90,
            check=False,
        )
        if res.returncode != 0 or not res.stdout.strip():
            log(f"claude CLI a échoué (code {res.returncode})")
            return None
        envelope = json.loads(res.stdout)
        content = envelope.get("result", "") if isinstance(envelope, dict) else ""
        return extract_json(content)
    except Exception as exc:
        log(f"claude CLI indisponible : {exc}")
        return None


def call_anthropic_api(prompt):
    api_key = os.environ.get("ANTHROPIC_API_KEY", "").strip()
    if not api_key:
        return None
    model = os.environ.get("CARAMEL_RELEASE_NOTES_MODEL", "claude-sonnet-4-20250514").strip()
    payload = json.dumps(
        {
            "model": model,
            "max_tokens": 2048,
            "messages": [{"role": "user", "content": prompt}],
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        "https://api.anthropic.com/v1/messages",
        data=payload,
        headers={
            "content-type": "application/json",
            "x-api-key": api_key,
            "anthropic-version": "2023-06-01",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        parts = [b.get("text", "") for b in data.get("content", []) if b.get("type") == "text"]
        return extract_json("\n".join(parts))
    except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, KeyError) as exc:
        log(f"API Anthropic indisponible : {exc}")
        return None


def normalize_entry(item):
    if isinstance(item, str):
        return {"text": item.strip(), "commits": []}
    if isinstance(item, dict):
        return {
            "text": str(item.get("text", "")).strip(),
            "commits": [str(h).strip() for h in item.get("commits", []) if str(h).strip()],
        }
    return {"text": "", "commits": []}


def validate(data, allowed_hashes):
    errs = []
    if not isinstance(data, dict):
        return ["racine JSON invalide"]
    for lang in ("en", "fr"):
        block = data.get(lang)
        if not isinstance(block, dict):
            errs.append(f"bloc '{lang}' manquant")
            continue
        if not str(block.get("title", "")).strip():
            errs.append(f"{lang}.title vide")
        if not str(block.get("intro", "")).strip():
            errs.append(f"{lang}.intro vide")
        all_texts = [str(block.get("title", "")), str(block.get("intro", ""))]
        for key in ("new", "improved", "fixed"):
            arr = block.get(key, [])
            if not isinstance(arr, list):
                errs.append(f"{lang}.{key} doit être une liste")
                continue
            for raw in arr:
                entry = normalize_entry(raw)
                if not entry["text"]:
                    errs.append(f"{lang}.{key} contient une entrée vide")
                all_texts.append(entry["text"])
                for h in entry["commits"]:
                    if allowed_hashes and h not in allowed_hashes:
                        errs.append(f"commit inconnu '{h}' dans {lang}.{key}")
        joined = " ".join(all_texts).lower()
        for term in FORBIDDEN_TERMS:
            if term.lower() in joined:
                errs.append(f"terme interne interdit '{term}' dans {lang}")
    return errs


def mechanical_draft(version, items):
    shown_fr = re.sub(r"-beta\.(\d+)$", r" bêta \1", version)
    shown_en = re.sub(r"-beta\.(\d+)$", r" Beta \1", version)
    buckets = {"new": [], "improved": [], "fixed": []}
    for c in items:
        desc = c["desc"][0].upper() + c["desc"][1:] if c["desc"] else c["subject"]
        entry = {"text": desc, "commits": [c["hash"]]}
        if c["type"] == "feat":
            buckets["new"].append(entry)
        elif c["type"] == "perf":
            buckets["improved"].append(entry)
        else:
            buckets["fixed"].append(entry)
    return {
        "en": {
            "title": f"Caramel {shown_en}",
            "intro": f"Release {shown_en} of Caramel.",
            "new": buckets["new"],
            "improved": buckets["improved"],
            "fixed": buckets["fixed"],
        },
        "fr": {
            "title": f"Caramel {shown_fr}",
            "intro": f"Version {shown_fr} de Caramel.",
            "new": buckets["new"],
            "improved": buckets["improved"],
            "fixed": buckets["fixed"],
        },
    }


def draft_dict(version, since, channel, no_ai):
    all_c = commits(since)
    items = user_commits(all_c)
    allowed = {c["hash"] for c in all_c}
    if not no_ai and items:
        prompt = build_prompt(version, channel, items)
        for label, fn in (("claude-cli", call_claude_cli), ("anthropic-api", call_anthropic_api)):
            data = fn(prompt)
            if data is None:
                continue
            errs = validate(data, allowed)
            if not errs:
                return data, f"IA ({label})"
            log(f"réponse {label} refusée : {'; '.join(errs)}")
    return mechanical_draft(version, items), "mécanique"


def format_lang_block(block, lang):
    lines = [f"<!-- lang: {lang} -->", f"# {block['title'].strip()}", "", block["intro"].strip(), ""]
    for key, label in SECTIONS[lang]:
        entries = [normalize_entry(x) for x in block.get(key, [])]
        entries = [e for e in entries if e["text"]]
        if entries:
            lines.append(f"## {label}")
            lines.append("")
            for e in entries:
                lines.append(f"- {e['text']}")
            lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def to_markdown(version, data, how):
    body = format_lang_block(data["en"], "en") + "\n" + format_lang_block(data["fr"], "fr")
    head = (
        f"<!-- Notes de version Caramel {version} ({how}).\n"
        f"     Source unique pour la release GitHub, CHANGELOG.md et caramel.video/changelog.\n"
        f"     Ce fichier peut être édité à la main avant publication : garder les balises « lang »\n"
        f"     et les titres de section. -->\n"
    )
    digest = hashlib.sha256(body.encode("utf-8")).hexdigest()[:16]
    return head + f"<!-- auto: {digest} -->\n" + body


def path_for(version):
    return os.path.join(NOTES_DIR, f"{version}.md")


def untouched(path):
    """Fichier encore tel que généré (empreinte identique) : peut être régénéré."""
    s = open(path, encoding="utf-8").read()
    m = re.search(r"<!-- auto: ([0-9a-f]{16}) -->\n", s)
    if not m:
        return False
    body = s[m.end() :]
    return hashlib.sha256(body.encode("utf-8")).hexdigest()[:16] == m.group(1)


def parse(version):
    src = FILE_OVERRIDE or path_for(version)
    s = open(src, encoding="utf-8").read()
    s = re.sub(r"<!--(?! lang:)[\s\S]*?-->\n?", "", s)
    blocks = {}
    for m in re.finditer(r"<!-- lang: (\w+) -->\n([\s\S]*?)(?=<!-- lang: |\Z)", s):
        lang, text = m.group(1), m.group(2)
        names = {n.lower(): k for k, n in SECTIONS.get(lang, SECTIONS["en"])}
        x = {"title": "", "intro": [], "new": [], "improved": [], "fixed": [], "extra": []}
        cur = None
        for line in text.splitlines():
            t = line.rstrip()
            if t.startswith("# ") and not x["title"]:
                x["title"] = t[2:].strip()
            elif t.startswith("## "):
                cur = names.get(t[3:].strip().lower(), "extra")
            elif re.match(r"^\s*[-*] ", t) and cur:
                x[cur].append(re.sub(r"^\s*[-*] ", "", t).strip())
            elif t.startswith("  ") and cur and x[cur]:
                x[cur][-1] += " " + t.strip()
            elif t.strip() and cur is None:
                x["intro"].append(t.strip())
            elif re.match(r"^!\[", t.strip()):
                x["extra"].append(t.strip())
        x["intro"] = " ".join(x["intro"])
        blocks[lang] = x
    if "en" not in blocks or "fr" not in blocks:
        sys.exit(f"release_notes : {src} doit contenir les blocs « lang: en » et « lang: fr »")
    return blocks


def lang_markdown(x, lang, heading="#", sub="##"):
    out = [f"{heading} {x['title']}", "", x["intro"], ""]
    for key, name in SECTIONS[lang]:
        if x[key]:
            out += [f"{sub} {name}", ""] + [f"- {i}" for i in x[key]] + [""]
    return "\n".join(out).rstrip() + "\n"


def image_for(version):
    for ext in ("png", "jpg", "jpeg", "gif", "webp"):
        p = os.path.join(NOTES_DIR, f"{version}.{ext}")
        if os.path.exists(p):
            return os.path.basename(p)
    return None


def render_github(version):
    b = parse(version)
    out = []
    img = image_for(version)
    if img:
        out += [
            f"![{b['en']['title']}](https://github.com/{REPO_SLUG}/blob/v{version}/release-notes/{img}?raw=true)",
            "",
        ]
    out += [
        lang_markdown(b["en"], "en", "##", "###"),
        "---",
        "",
        "<details open>",
        "<summary><strong>Français</strong></summary>",
        "",
        lang_markdown(b["fr"], "fr", "##", "###"),
        "</details>",
    ]
    return "\n".join(out).rstrip() + "\n"


def render_changelog(version):
    b = parse(version)["fr"]
    date = datetime.date.today().isoformat()
    shown = re.sub(r"-beta\.(\d+)$", r" bêta \1", version)
    section = f"## {shown} — {date} — {b['title']}\n\n{b['intro']}\n\n"
    for key, name in SECTIONS["fr"]:
        if b[key]:
            section += f"### {name}\n\n" + "".join(f"- {i}\n" for i in b[key]) + "\n"
    p = os.path.join(ROOT, "CHANGELOG.md")
    s = open(p, encoding="utf-8").read() if os.path.exists(p) else "# Changelog\n"
    pat = re.compile(r"^## " + re.escape(shown) + r" — [\s\S]*?(?=^## |\Z)", re.M)
    if pat.search(s):
        s = pat.sub(section, s, count=1)
    else:
        i = s.find("\n## ")
        s = s[: i + 1] + section + s[i + 1 :] if i >= 0 else s.rstrip() + "\n\n" + section
    open(p, "w", encoding="utf-8").write(s)


def render_json(version):
    b = parse(version)
    payload = {
        "version": version,
        "channel": "beta" if "-beta." in version else "stable",
        "date": datetime.date.today().isoformat(),
        "image": image_for(version),
        "en": {k: b["en"][k] for k in ("title", "intro", "new", "improved", "fixed")},
        "fr": {k: b["fr"][k] for k in ("title", "intro", "new", "improved", "fixed")},
    }
    return json.dumps(payload, ensure_ascii=False, indent=2) + "\n"


def main():
    a = sys.argv[1:]
    if len(a) < 2:
        sys.exit(__doc__)
    cmd, version = a[0], a[1].lstrip("v")
    opts = a[2:]

    def opt(name, default=None):
        return opts[opts.index(name) + 1] if name in opts else default

    global FILE_OVERRIDE
    FILE_OVERRIDE = opt("--file")

    if cmd == "draft":
        p = path_for(version)
        if os.path.exists(p) and "--force" not in opts and not ("--refresh" in opts and untouched(p)):
            log(f"{os.path.relpath(p, ROOT)} existe déjà : conservé")
            return
        since = opt("--since") or previous_tag(version)
        if opt("--from-json"):
            d = json.load(open(opt("--from-json"), encoding="utf-8"))
            how = opt("--how", "rédigée")
            errs = validate(d, {c["hash"] for c in commits(since)})
            if errs:
                sys.exit("release_notes : réponse refusée : " + " ; ".join(errs))
        else:
            d, how = draft_dict(version, since, opt("--channel", ""), "--no-ai" in opts)
        os.makedirs(NOTES_DIR, exist_ok=True)
        open(p, "w", encoding="utf-8").write(to_markdown(version, d, how))
        log(f"{os.path.relpath(p, ROOT)} écrit ({how}, commits depuis {since or 'le début'})")
    elif cmd == "render":
        if "--github" in opts:
            sys.stdout.write(render_github(version))
        elif "--changelog" in opts:
            render_changelog(version)
        elif "--json" in opts:
            sys.stdout.write(render_json(version))
        else:
            sys.exit(__doc__)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
