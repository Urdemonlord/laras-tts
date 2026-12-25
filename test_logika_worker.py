"""Tes logika_worker: jalan tanpa model, tanpa dependensi di luar stdlib.

Jalankan: python3 -m unittest test_logika_worker
"""
import os
import unittest
from unittest import mock

from logika_worker import berhenti_awal, env_float


def baca(nilai, bawaan=0.15):
    with mock.patch.dict(os.environ, {"UJI_FLOAT": nilai}):
        return env_float("UJI_FLOAT", bawaan)


class EnvFloat(unittest.TestCase):
    def test_nilai_sah_dibaca(self):
        # Semua bentuk ini diterima parse f32 Rust juga.
        self.assertEqual(baca("0.2"), 0.2)
        self.assertEqual(baca("+0.2"), 0.2)
        self.assertEqual(baca("-3"), -3.0)
        self.assertEqual(baca(".5"), 0.5)
        self.assertEqual(baca("1."), 1.0)
        self.assertEqual(baca("1e-1"), 0.1)
        self.assertEqual(baca("1E5"), 100000.0)

    def test_env_tidak_ada_jatuh_ke_bawaan(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(env_float("UJI_FLOAT", 0.15), 0.15)

    def test_yang_ditolak_rust_jatuh_ke_bawaan(self):
        # float() Python menerima tiga baris pertama; parse Rust menolak
        # semuanya, jadi worker harus menolak juga supaya ambangnya sama
        # dengan ambang di kunci cache gateway.
        for rusak in (" 0.2", "0.2 ", "1_0", "0_15", "١.٥",
                      "abc", "", "0,15", ".", "+", "1e", "1e+", ".e5",
                      "0x10", "--1"):
            self.assertEqual(baca(rusak), 0.15, rusak)

    def test_nan_inf_jatuh_ke_bawaan(self):
        for rusak in ("nan", "NaN", "+nan", "-nan", "inf", "-inf",
                      "infinity", "1e999"):
            self.assertEqual(baca(rusak), 0.15, rusak)


class BerhentiAwal(unittest.TestCase):
    def test_di_bawah_dan_sama_ambang_berhenti(self):
        self.assertTrue(berhenti_awal(0.10, 0.15))
        self.assertTrue(berhenti_awal(0.15, 0.15))
        self.assertTrue(berhenti_awal(0.0, 0.0))

    def test_di_atas_ambang_lanjut(self):
        self.assertFalse(berhenti_awal(0.16, 0.15))
        self.assertFalse(berhenti_awal(0.01, 0.0))

    def test_ambang_negatif_tidak_pernah_berhenti(self):
        self.assertFalse(berhenti_awal(0.0, -1))
        self.assertFalse(berhenti_awal(0.0, -0.15))


if __name__ == "__main__":
    unittest.main()
