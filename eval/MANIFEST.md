# Set eval terkunci Laras, Fase 0

Dibekukan 30 Desember 2026. Set ini tidak berubah sesudah baseline pertama.
Perubahan apa pun membuat set baru dengan nama baru.

| Set | Isi | Status |
|---|---|---|
| set-sulit-300.jsonl | 300 kalimat, 6 kategori x 50: nama-tempat, istilah-teknis, angka-mata-uang, code-switching, kata-berimbuhan, enumerasi-seru | terkunci |
| Tatoeba 394 | set lama README | berkas sumber tidak ada di repo, perlu dipulihkan atau diganti set baru bernama lain |
| LEMAS eval 153 | eval resmi model card anak10thn | diunduh saat baseline Kaggle |

SHA-256 set-sulit-300.jsonl:
e1a706bd75b085b8c2fa51b8ab501434eb9f5f723fc75a2f0b594170ab9b2e8d

Baseline dijalankan di Kaggle GPU sesuai keputusan Arya 30 Desember 2026:
notebook baseline-kaggle.ipynb, model pocket-tts-indonesian 6 layer commit
17257664, suara prompt CC0 dari repo model, ASR Whisper large-v3 bahasa
Indonesia, WER per kalimat dan per kategori.

Batas jujur: set sulit dibuat dari templat, jadi kalimatnya teratur.
Ia mengukur artikulasi kategori sulit, bukan keragaman bahasa alami.

## Baseline 30 Desember 2026, Kaggle T4 x2

300 kasus, WER median 0, mean 8,92 persen, kalimat bersih 54 persen.
Per kategori mean: istilah-teknis 0 persen, kata-berimbuhan 1,82 persen,
code-switching 1,93 persen, nama-tempat 5,17 persen, enumerasi-seru
7,17 persen, angka-mata-uang 37,42 persen.

Peringatan pengukuran: angka kategori terakhir menggelembung karena
Whisper menulis digit sedangkan referensi mengeja kata bilangan.
Normalisasi skor harus menyamakan digit dan kata bilangan sebelum
model baru dibandingkan. Set kalimatnya tidak berubah, cara skor yang
diperbaiki dan dicatat.

Median 0 bukan berarti setara ElevenLabs. Kalimat templat teratur dan
istilah teknis ternyata sudah sempurna. Yang masih bocor: nama, enumerasi,
dan ekor kasus buruk yang menarik mean. Generate 19,2 menit untuk 300
kalimat, beberapa klip menyentuh batas panjang tanpa EOS.

Koreksi skor angka, 30 Desember 2026 dini hari: sesudah normalisasi digit,
kata bilangan, dan Rp di depan jumlah, kategori angka-mata-uang menjadi
WER median 0, mean 0,24 persen, kalimat bersih 98 persen, 49 dari 50.
Baseline keseluruhan terkoreksi: mean 2,72 persen, kalimat bersih sekitar
70,3 persen. Angka 37,42 persen sebelumnya murni artefak format.
Kesimpulan berubah: angka bukan kelemahan model. Kelemahan nyata tersisa
nama-tempat 5,17 persen dan enumerasi-seru 7,17 persen.

Diagnosis nama dan enumerasi, 30 Desember 2026: enumerasi gagal bukan
karena item hilang, semua item terbaca. Semua 50 kalimat mengarang kata
ekor sesudah tanda seru yang di luar kosakata. Split item jadi kalimat
pendek memperburuk, mean 5,17 ke 10,42 persen. Penggantian tanda seru
jadi titik menyembuhkan: mean 6,25 ke 0,58 persen, bersih 0 ke 92 persen.
Sudah masuk normalizer src/lang/id.rs dengan tes.

Nama: Afendi jadi Avendi 10 dari 10, Rochmawati jadi Rosmawati 10 kali,
Balikpapan terpecah 5 kali. Ejaan ulang Affendi tetap Avendi dan
Rokhmawati jadi Rohmawati, jadi tidak ada entri FONEM yang lolos ukur.
Nama mean hanya bergerak 5,17 ke 4,83 persen.
