"""Builds the word lists the app and the cli read.

    python tools/build_wordlists.py

wordlists/dark.tsv is hand-tuned and kept as is. wordlists/dictionary.tsv is
rebuilt from NLTK's English word list plus WordNet, so you only need this
script if you want to change it. The app's build copies the lists in by itself,
and the cli finds them here when run from a checkout.

Line format everywhere: name <TAB> category <TAB> weight
A higher weight means the name comes up earlier (it's a weighted shuffle).
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LISTS = ROOT / "wordlists"
CORPORA = ["words", "wordnet", "omw-1.4"]
VALID = re.compile(r"^[a-z]{4,15}$")  # x handles: 4-15 chars, we keep plain letters for dictionary words


def ensure_nltk():
    """Installs nltk and the corpora it needs if they're missing."""
    try:
        import nltk  # noqa: F401
    except ImportError:
        print("installing nltk...")
        subprocess.check_call([sys.executable, "-m", "pip", "install", "--quiet", "nltk"])
    import nltk

    for name in CORPORA:
        # corpora can be installed unzipped or as a .zip, either is fine
        try:
            nltk.data.find(f"corpora/{name}")
        except LookupError:
            try:
                nltk.data.find(f"corpora/{name}.zip")
            except LookupError:
                print(f"downloading nltk corpus: {name}")
                nltk.download(name, quiet=True)


def zipf_or_none():
    """wordfreq is optional; with it, common words get a higher weight."""
    try:
        from wordfreq import zipf_frequency
        return lambda w: zipf_frequency(w, "en")
    except ImportError:
        return None


def build_dictionary() -> int:
    ensure_nltk()
    from nltk.corpus import wordnet, words

    names = {w.lower() for w in words.words()}
    names |= {w.lower() for w in wordnet.all_lemma_names() if "_" not in w}
    names = sorted(n for n in names if VALID.match(n))

    zipf = zipf_or_none()
    lines = []
    for n in names:
        weight = 1.0
        if zipf:
            # well-known words (zipf 2-5) first, very common filler last
            z = zipf(n)
            weight = 2.0 if 2.0 <= z <= 5.0 else 1.4 if z > 0 else 1.0
        if len(n) <= 6:
            weight *= 1.3  # short names are worth more
        lines.append(f"{n}\tdictionary\t{weight:g}")

    (LISTS / "dictionary.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return len(lines)


def main():
    LISTS.mkdir(exist_ok=True)
    count = build_dictionary()
    print(f"dictionary.tsv: {count:,} words")


if __name__ == "__main__":
    main()
