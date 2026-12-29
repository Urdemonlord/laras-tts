"""Sync the embedded skor.py copy inside Kaggle notebooks.

Notebooks run standalone on Kaggle, so they embed eval/skor.py verbatim.
This script is the single sync path: edit skor.py, run this, commit both.
Use --check to fail when a notebook copy has drifted.
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).parent
# Notebooks that embed skor.py. baseline-kaggle.ipynb scores with jiwer
# instead, so it is not in this list. A missing block in a listed
# notebook is an error, not a skip.
NOTEBOOKS = (
    "baseline-angka-kaggle.ipynb",
    "diagnosis-nama-enumerasi-kaggle.ipynb",
    "perbaikan-nama-enumerasi-kaggle.ipynb",
)
BLOCK = re.compile(r'"""WER scoring.*?    print\("skor ok"\)\n', re.S)


def synced(notebook, skor):
    data = json.loads(notebook.read_text())
    changed = False
    found = False
    for cell in data["cells"]:
        source = "".join(cell.get("source", []))
        if BLOCK.search(source):
            found = True
            new = BLOCK.sub(lambda _: skor, source, count=1)
            if new != source:
                cell["source"] = new.splitlines(keepends=True)
                changed = True
    return data, changed, found


def main():
    check = "--check" in sys.argv
    skor = (HERE / "skor.py").read_text()
    drift = []
    missing = []
    for notebook in (HERE / name for name in NOTEBOOKS):
        if not notebook.exists():
            missing.append(notebook.name)
            continue
        data, changed, found = synced(notebook, skor)
        if not found:
            missing.append(notebook.name)
        if changed:
            drift.append(notebook.name)
            if not check:
                notebook.write_text(json.dumps(data, indent=1) + "\n")
    if missing:
        print("missing skor.py block:", ", ".join(missing))
        return 1
    if drift and check:
        print("drift:", ", ".join(drift))
        return 1
    print("synced:" if drift else "already in sync", ", ".join(drift))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
