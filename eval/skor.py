"""WER scoring with Indonesian digit and number-word equivalence.

Whisper writes digits (12.500) while references spell number words
(dua belas ribu lima ratus). Without this normalization the
angka-mata-uang category measures formatting, not articulation.
Both sides are converted to spelled words before token comparison.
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
    if n < 1000000000:
        return spell(n // 1000000) + " juta" + \
            (" " + spell(n % 1000000) if n % 1000000 else "")
    return str(n)


def normalize(text):
    text = text.lower()
    # Rp12.500 means dua belas ribu lima ratus rupiah, unit after amount
    text = re.sub(r"rp\s*(\d{1,3}(?:\.\d{3})+|\d+)",
                  lambda m: " " + spell(int(m.group(1).replace(".", "")))
                  + " rupiah ", text)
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
    ]
    for ref, hyp, expected in cases:
        got = wer(ref, hyp)
        print(f"{got:.3f}  ref={ref!r} hyp={hyp!r} expected={expected}")
        if expected is not None:
            assert abs(got - expected) < 1e-9, (ref, hyp, got)
    print("skor ok")
