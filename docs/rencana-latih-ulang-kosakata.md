# Rencana latih ulang kosakata 8 sampai 16 ribu

Tujuan: menutup gap artikulasi Laras terhadap TTS kelas ElevenLabs khusus
Bahasa Indonesia. Ukuran keberhasilan bukan rasa, tapi WER median di bawah
5 persen pada set terkunci, tanpa seleksi take, kemiripan suara tidak turun,
dan RTF CPU tetap di bawah 0,5.

## Keadaan sekarang, terverifikasi dari model card anak10thn

- Tokenizer BPE 4.000 piece, normalisasi nmt_nfkc_cf, case folding.
- Data LEMAS Indonesia 502 jam, 298.652 utterance, filter durasi minimal
  4 detik dan alignment confidence minimal 0,8. Audio sumber 16 kHz.
- Teacher 24 layer dari Pocket TTS Inggris, embedding teks diinisialisasi
  ulang, berhenti di 87.500 step karena validasi datar sejak 42.500.
  Sekitar 8 hari di satu Tesla T4, 0,29 step per detik.
- Student 6 layer hasil distilasi kedalaman, 50.000 step, sekitar 1,2 hari
  di T4. Loss validasi masih turun di akhir, artinya student belum jenuh.
- Hasil student: WER median 9,09 persen di eval LEMAS, 6,74 persen di teks
  berita bersih 87 kata, kemiripan 0,939, UTMOS 2,68. Di set Tatoeba Laras:
  WER 0,19 sampai 0,22 satu take, 0,108 dengan seleksi ASR 3 take.
- Kelemahan tercatat: angka digit di luar kosakata, tanda seru di luar
  kosakata, narasi formal di luar domain, aksen daerah tidak tercakup,
  suara hasil kloning cenderung seragam antar pembicara, audio terbatas
  pita 16 kHz.

## Hipotesis yang diuji

Kosakata 4.000 memaksa kata Indonesia yang panjang dan berimbuhan pecah jadi
banyak potongan kecil. Model harus merakit bunyi dari potongan, dan di kata
langka rakitannya salah. Kosakata 8.000 sampai 16.000 membuat kata utuh dan
imbuhan umum jadi satu token, artikulasi naik, urutan token lebih pendek.

Risiko sebaliknya juga nyata: embedding lebih besar berarti tiap token
langka lebih jarang terlihat saat latih. Pada 502 jam data, 16.000 bisa
kelaparan contoh. Karena itu 8.000 adalah kandidat utama dan 16.000 adalah
pembanding, bukan langsung lompat ke yang terbesar.

## Fase 0, kunci pengukuran dulu, 2 sampai 3 hari

1. Bekukan tiga set eval sebelum latih apa pun:
   - Tatoeba 394 kalimat yang sudah dipakai Laras.
   - Eval LEMAS 153 pasangan lintas kalimat, 116 pembicara.
   - Set sulit baru 300 kalimat: nama orang dan tempat Indonesia, istilah
     teknis, angka dan mata uang yang dieja, code-switching Indonesia
     Inggris, tanda seru, kata berimbuhan panjang, enumerasi panjang.
2. Catat baseline model sekarang di ketiganya: WER median dan korpus,
   persen kalimat bersih, kemiripan dengan jangkar pembicara sama dan
   beda, UTMOS, RTF di 4 vCPU, latency byte pertama streaming.
3. Siapkan uji dengar buta 30 kalimat lawan ElevenLabs dan lawan model
   sekarang. Ini bukti eksternal, bukan skor internal.

Gerbang lolos: baseline tertulis dan set terkunci tidak berubah sesudah ini.

## Fase 1, tokenizer, 1 minggu

1. Korpus teks sama dengan latih: transkrip LEMAS yang sudah dipulihkan
   tanda baca dan truecasing-nya. Tambah teks formal Indonesia bersih untuk
   narasi, dan kalimat code-switching, supaya kosakata baru benar-benar
   berisi kata yang selama ini gagal.
2. Latih BPE 8.000 dan 16.000 dengan normalisasi yang sama. Pertahankan
   pemetaan tanda hubung ke spasi dan case folding.
3. Masukkan yang selama ini di luar kosakata: tanda seru, digit sebagai
   token cadangan, dan simbol mata uang. Normalizer Laras tetap mengeja
   angka, tapi model tidak lagi buta total saat digit lolos.
4. Ukur fertilitas: rata-rata token per kata di set sulit, persen kata utuh
   jadi satu token, dan cakupan kata set sulit. Pilih ukuran dengan
   fertilitas terendah tanpa token mati di atas 20 persen.

Gerbang lolos: satu ukuran terpilih dengan angka, bukan selera.

## Fase 2, data, 1 sampai 2 minggu, jalan paralel

Kosakata besar tanpa data tambahan hanya memindahkan masalah. Tambahan
yang paling bernilai, urut:

1. Sisa shard LEMAS Indonesia di luar satu shard yang sudah dipakai,
   filter yang sama. Ini tambahan jam termurah.
2. Common Voice Indonesia untuk keragaman pembicara dan aksen, audio
   48 kHz membantu batas pita 16 kHz yang menekan UTMOS.
3. Narasi formal: rekaman baca berita dan buku audio berlisensi bebas,
   karena domain itu yang dinyatakan di luar cakupan model sekarang.
4. Kalimat sintetis kaya kata langka, pola dari model Jepang: sintesis
   kalimat berisi kata sulit dengan banyak suara, simpan hanya yang
   transkrip ASR-nya cocok. Kata dipilih tanpa melihat set eval terkunci.

Semua data baru melewati filter durasi dan alignment yang sama, split per
rekaman dan per pembicara, tidak ada pembicara eval di data latih.

## Fase 3, teacher, komputasi utama

1. Mulai dari Pocket TTS Inggris 24 layer, embedding teks diinisialisasi
   ulang untuk tokenizer baru, backbone ditransfer. Resep yang sama dengan
   anak10thn, kode di fork anak10thn/pocket-tts cabang indonesian.
2. trail_sec 0,6 sejak awal, pelajaran dari latih ulang September: target
   yang terpotong di tengah kata merusak WER lebih dari apa pun.
3. Learning rate 2e-4, batch 64, fp16 di T4 atau bf16 di GPU lebih baru.
   Berhenti saat validasi datar, bukan mengejar angka step. Acuan lama:
   datar di 42.500, berhenti 87.500.
4. Checkpoint tiap 10.000 step dievaluasi di set terkunci kecil, bukan
   hanya loss. Loss datar bukan berarti WER datar.

Perkiraan komputasi, jujur sebagai perkiraan:

| Pilihan | Kecepatan acuan | Teacher sekitar 90 ribu step |
|---|---|---|
| 1x T4 Kaggle gratis | 0,29 step per detik | sekitar 3,6 hari jalan terus, terpotong sesi |
| 2x T4 Kaggle | belum terukur di resep ini | ukur dulu 1.000 step sebelum komitmen |
| 1x A100 atau H100 sewa | beberapa kali T4 | hitungan hari, bukan minggu |

Keputusan Arya 30 Desember 2026: pakai Kaggle GPU. Konsekuensinya sesi
terpotong dan checkpoint harus disalin keluar tiap sesi, jadi latih
teacher dipecah per 10.000 step dengan resume dari checkpoint terakhir.
Smoke test 1.000 step tetap wajib untuk mengukur kecepatan nyata di
T4 x2 sebelum komitmen jadwal.

## Fase 4, student dan distilasi

1. Distilasi kedalaman ke 6 layer, distill_cfg_coef 2,0, lr 4e-4 cosine.
2. Student lama belum jenuh di 50.000 step. Naikkan ke 100.000 step dan
   bandingkan di 50.000, 75.000, 100.000. Ini tuas termurah yang sudah
   terbukti belum habis.
3. Inisialisasi dari layer teacher 0, 1, 2, 21, 22, 23 seperti resep
   komunitas lain.

## Fase 5, ekspor dan integrasi Laras

1. Ekspor ONNX int8 dengan pola bundle yang sekarang, verifikasi paritas
   lawan PyTorch dan sha256 tiap berkas.
2. Ukur ukuran bundle: embedding 16.000 menaikkan text_conditioner dari
   15,6 MB, pastikan total tetap masuk akal untuk CPU dan unduhan.
3. Sweep eos-threshold di set terkunci penuh, bukan subset.
4. Pasang di Laras di belakang flag model, A/B lawan bobot sekarang di
   sample yang sama, baru jadikan default.
5. Perbarui README dengan angka baru dan angka lama yang digantikan,
   termasuk yang gagal.

## Gerbang keputusan

- Sesudah Fase 1: kalau fertilitas 8.000 tidak lebih baik dari 4.000 di set
  sulit, hipotesis kosakata salah, berhenti dan alihkan ke data.
- Sesudah teacher 40.000 step: kalau WER set terkunci tidak bergerak
  terhadap baseline, jangan bakar komputasi sampai 90.000.
- Sesudah student: rilis hanya kalau WER median set sulit turun minimal
  sepertiga, kemiripan tidak turun, dan RTF tetap di bawah 0,5.
- Kalau semua gerbang gagal: hasilnya tetap diterbitkan sebagai laporan
  negatif. Itu yang membedakan riset dari slop.

## Yang tidak diselesaikan rencana ini

Emosi dan prosodi ekspresif, konsistensi suara antar chunk panjang, dan
batas pita audio 16 kHz. Itu pekerjaan berikutnya, dan urutannya sesudah
artikulasi beres, karena suara ekspresif yang salah kata tetap tidak
terpakai.
