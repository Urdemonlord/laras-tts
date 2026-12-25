"""Logika murni worker.py: tanpa model, bisa dites tanpa memuat apa pun.

Dipisah dari worker.py karena worker memuat model saat import, jadi
fungsi di sini tidak akan pernah bisa dites kalau tinggal di sana.
"""
import math
import os
import re

# Grammar float yang sama dengan parse f32 Rust di gateway (src/main.rs
# dan src/native.rs membaca ASR_ACCEPT dari env yang sama). float()
# Python lebih longgar: ia menerima spasi di tepi, underscore antar
# digit, dan digit non-ASCII, yang semuanya ditolak Rust. Tanpa
# penjaga ini ASR_ACCEPT=" 0.2 " membuat ambang worker 0.2 sementara
# ambang di kunci cache jatuh ke bawaan 0.15. nan/inf tidak lolos
# pola ini dan jatuh ke bawaan, sama seperti filter is_finite di Rust.
_POLA_FLOAT = re.compile(r"[+-]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][+-]?[0-9]+)?")


def env_float(nama, bawaan):
    """Baca env float; nilai rusak atau nan/inf jatuh ke bawaan.

    Tanpa penjaga ini ASR_ACCEPT=abc membuat worker crash saat import,
    dan ASR_ACCEPT=nan mematikan berhenti awal diam-diam karena semua
    perbandingan WER dengan nan bernilai False.
    """
    mentah = os.environ.get(nama)
    if mentah is None or _POLA_FLOAT.fullmatch(mentah) is None:
        return bawaan
    nilai = float(mentah)
    return nilai if math.isfinite(nilai) else bawaan


def berhenti_awal(wer, ambang):
    """Apakah take ini sudah cukup bagus untuk berhenti membuat take lain.

    Berlaku untuk semua best-of-N di worker, sama dengan backend native:
    teks utuh maupun per kalimat. Ambang negatif = jangan berhenti
    awal, selalu buat semua take. Tanpa ASR fungsi ini tidak pernah
    dipanggil, karena tidak ada WER yang bisa dibandingkan.
    """
    return ambang >= 0 and wer <= ambang
