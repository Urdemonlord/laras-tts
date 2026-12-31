"""WER scoring with Indonesian digit and number-word equivalence.

Whisper writes digits (12.500) while references spell number words
(dua belas ribu lima ratus). Without this normalization the
angka-mata-uang category measures formatting, not articulation.
Both sides are converted to spelled words before token comparison.

Single source: this file. Kaggle notebooks embed a copy because they run
standalone; sync them with eval/sinkron-skor.py, never edit copies by hand.
"""
import re

UNITS = ["nol", "satu", "dua", "tiga", "empat", "lima", "enam",
         "tujuh", "delapan", "sembilan", "sepuluh", "sebelas"]


def spell(n):
    if n < 12:
        return UNITS[n]
    if n < 20:
        return spell(n - 10) + " belas"
    if n < 100:
        return spell(n // 10) + " puluh" + (" " + spell(n % 10) if n % 10 else "")
    if n < 200:
        return "seratus" + (" " + spell(n - 100) if n % 100 else "")
    if n < 1000:
        return spell(n // 100) + " ratus" + (" " + spell(n % 100) if n % 100 else "")
    if n < 2000:
        return "seribu" + (" " + spell(n - 1000) if n % 1000 else "")
    if n < 1000000:
        return spell(n // 1000) + " ribu" + (" " + spell(n % 1000) if n % 1000 else "")
    for scale, name in [(10**15, "kuadriliun"), (10**12, "triliun"),
                        (10**9, "miliar"), (10**6, "juta")]:
        if n >= scale:
            rest = n % scale
            return spell(n // scale) + " " + name + \
                (" " + spell(rest) if rest else "")
    return str(n)


def spell_decimal(int_part, frac_part):
    words = spell(int(int_part.replace(".", ""))) + " koma"
    return words + "".join(" " + UNITS[int(d)] for d in frac_part)


def normalize(text):
    text = text.lower()
    # Rp12.500 means dua belas ribu lima ratus rupiah, unit after amount
    text = re.sub(r"rp\s*(\d{1,3}(?:\.\d{3})+|\d+)(?:,(\d+))?",
                  lambda m: " " + (spell_decimal(m.group(1), m.group(2))
                                   if m.group(2) else
                                   spell(int(m.group(1).replace(".", ""))))
                  + " rupiah ", text)
    # Decimal comma: 12,5 and 1.250,75 read as koma plus digit by digit
    text = re.sub(r"(\d{1,3}(?:\.\d{3})+|\d+),(\d+)",
                  lambda m: " " + spell_decimal(m.group(1), m.group(2)) + " ",
                  text)
    text = text.replace("%", " persen ")
    # 12.500 and 1.200.000 thousand separators, then plain digits
    text = re.sub(r"\d{1,3}(?:\.\d{3})+",
                  lambda m: " " + spell(int(m.group().replace(".", ""))) + " ",
                  text)
    text = re.sub(r"\d+", lambda m: " " + spell(int(m.group())) + " ", text)
    text = re.sub(r"[^a-z ]", " ", text)
    # Whisper writes Rp12.500, references spell rupiah
    return ["rupiah" if token == "rp" else token
            for token in text.split()]


def wer(reference, hypothesis):
    ref, hyp = normalize(reference), normalize(hypothesis)
    if not ref:
        return 0.0 if not hyp else 1.0
    dist = list(range(len(hyp) + 1))
    for i, ref_word in enumerate(ref, 1):
        prev, dist[0] = dist[0], i
        for j, hyp_word in enumerate(hyp, 1):
            cur = dist[j]
            dist[j] = min(dist[j] + 1, dist[j - 1] + 1,
                          prev + (ref_word != hyp_word))
            prev = cur
    return dist[len(hyp)] / len(ref)


if __name__ == "__main__":
    cases = [
        ("harga dua belas ribu lima ratus rupiah",
         "harga 12.500 rupiah", 0.0),
        ("satu juta dua ratus ribu rupiah",
         "1.200.000 rupiah", 0.0),
        ("tiga ratus tujuh puluh lima ribu rupiah",
         "375.000 rupiah", 0.0),
        ("sembilan ratus delapan puluh ribu rupiah",
         "980 ribu rupiah", None),
        ("halo dunia", "halo dunia", 0.0),
        ("halo dunia", "halo", 0.5),
        ("satu miliar rupiah", "1000000000 rupiah", 0.0),
        ("dua triliun lima ratus miliar rupiah",
         "2.500.000.000.000 rupiah", 0.0),
        ("naik dua belas koma lima persen", "naik 12,5 persen", 0.0),
        ("naik dua belas koma lima persen", "naik 12,5%", 0.0),
        ("satu koma nol lima", "1,05", 0.0),
    ]
    for ref, hyp, expected in cases:
        got = wer(ref, hyp)
        print(f"{got:.3f}  ref={ref!r} hyp={hyp!r} expected={expected}")
        if expected is not None:
            assert abs(got - expected) < 1e-9, (ref, hyp, got)
    print("skor ok")
