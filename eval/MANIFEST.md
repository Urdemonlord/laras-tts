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

## Temperature 0,5 lawan bawaan lama, 30 Des 2026

Sapu dengar Arya memilih temperature Laras 0,5 dari 0,1/0,3/0,5/0,7.
Skala Laras adalah akar temperature, jadi padanan pocket-tts: lama 0,3,
baru 0,71. Diukur di Kaggle GPU T4 x2, notebook
https://www.kaggle.com/code/aryaafendi/notebook51d5b7f534/edit, set sulit
300 utuh, tanda seru dinormalisasi, skor.py tetap, Whisper large-v3.

- temp 0,3: mean WER 1,53%, median 0, bersih 86,3%
- temp 0,71: mean WER 2,10%, median 0, bersih 81,0%
- Selisih +0,57 poin, bersih turun 5,3 poin. Kategori terburuk tetap
  nama-tempat di dua-duanya, 5,17% ke 5,83%.

Gerbang Fase A "WER tidak memburuk" tidak lolos secara ketat. Keputusan
tukar-menukar ada di Arya: terima demi suara hidup, turunkan titik, atau
tetap di bawaan lama.

Temperature Laras 0,35 (padanan pocket-tts 0,59), Kaggle
https://www.kaggle.com/code/aryaafendi/notebook72ef74efd0/edit:
mean WER 1,89%, median 0, bersih 81,7%. Di antara lama 1,53%/86,3% dan
0,5 di 2,10%/81,0%. Sampel dengar 0,35 disetujui Arya 30 Des 2026.
