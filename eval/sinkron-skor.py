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
BLOCK = re.compile(r'"""WER scoring.*?    print\("skor ok"\)\n', re.S)


def synced(notebook, skor):
    data = json.loads(notebook.read_text())
    changed = False
    for cell in data["cells"]:
        source = "".join(cell.get("source", []))
        if BLOCK.search(source):
            new = BLOCK.sub(lambda _: skor, source, count=1)
            if new != source:
                cell["source"] = new.splitlines(keepends=True)
                changed = True
    return data, changed


def main():
    check = "--check" in sys.argv
    skor = (HERE / "skor.py").read_text()
    drift = []
    for notebook in sorted(HERE.glob("*kaggle.ipynb")):
        data, changed = synced(notebook, skor)
        if changed:
            drift.append(notebook.name)
            if not check:
                notebook.write_text(json.dumps(data, indent=1) + "\n")
    if drift and check:
        print("drift:", ", ".join(drift))
        return 1
    print("synced:" if drift else "already in sync", ", ".join(drift))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
