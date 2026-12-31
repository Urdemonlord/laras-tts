# Protokol rekaman Fase B

Tujuan: 10 sampai 20 jam suara ekspresif Indonesia bersih, 48 kHz,
dengan izin tertulis, untuk melatih Laras hidup. Bukan data curian,
bukan suara hasil TTS komersial.

## Siapa

5 sampai 10 penutur asli Bahasa Indonesia. Campuran laki-laki dan
perempuan, umur beragam. Tiap penutur membaca seluruh naskah 438 kalimat
kalau sanggup, sekitar 60 sampai 90 menit rekaman bersih per orang.
Teks yang sama di semua penutur itu disengaja: model belajar emosi dan
gaya, bukan menghafal kalimat.

Kalau penutur hanya sanggup separuh, prioritaskan kategori emosi:
senang, sedih, marah, terkejut, bisik. Netral sudah banyak di LEMAS.

## Alat dan ruangan

- HP atau mikrofon apa pun yang merekam WAV 48 kHz tanpa kompresi.
  Aplikasi perekam bawaan yang menyimpan WAV atau FLAC. Bukan MP3,
  bukan rekaman WhatsApp, itu terkompresi dan 16 kHz.
- Ruangan senyap, jauh dari jalan. Kipas dan AC mati selama rekaman.
  Lemari pakaian penuh baju adalah studio dadakan terbaik.
- Jarak mulut ke mikrofon 15 sampai 20 cm, sedikit menyamping supaya
  huruf P dan B tidak meledak.
- Tes 10 detik dulu, dengarkan dengan earphone. Kalau ada dengung,
  gema, atau suara kendaraan, pindah ruangan sebelum lanjut.

## Cara membaca

- Satu berkas per kalimat. Nama berkas: id kalimat, contoh senang-001.wav.
  Di HP, rekam per kalimat memang repot. Alternatif: rekam per kategori
  satu berkas panjang dengan jeda tiga detik antar kalimat, nanti
  dipotong otomatis pakai deteksi senyap. Sebutkan id di awal tiap
  kalimat hanya kalau rekam panjang, nanti dipotong sekalian.
- Baca sesuai tag kategori. Senang itu senang beneran, bukan teriak.
  Marah itu tegas dan keras, bukan berteriak sampai suara pecah.
  Bisik itu berbisik jelas, bukan suara serak.
- Salah baca: berhenti, jeda, ulangi kalimat dari awal. Jangan
  membetulkan di tengah kalimat.
- Istirahat tiap 15 menit. Suara lelah terdengar dan merusak data.
- Minum air putih. Hindari kopi dan susu sebelum rekaman, membuat
  mulut berlendir dan bunyi klik.

## Sesudah rekaman

- Berkas masuk folder per penutur: data-ekspresif/<kode-penutur>/.
  Kode penutur bukan nama asli, contoh P01, P02.
- Isi manifest.csv: kode penutur, id kalimat, nama berkas, tanggal,
  alat, ruangan. Template ada di manifest-template.csv.
- Surat persetujuan ditandatangani sebelum rekaman pertama, bukan
  sesudah. Template di persetujuan.md.
- Pemeriksaan otomatis sebelum latih: durasi 2 sampai 15 detik,
  tidak clipping, SNR di atas 30 dB, transkrip Whisper cocok dengan
  naskah. Yang gagal dibuang atau direkam ulang, bukan diperbaiki
  pakai filter.

## Garis keras

- Tanpa persetujuan tertulis, suara tidak dipakai. Titik.
- Tidak melatih dari keluaran ElevenLabs atau TTS komersial lain.
  Melanggar ketentuan mereka dan meracuni lisensi Laras.
- Penutur boleh menarik izinnya. Suaranya dihapus dari data latih
  berikutnya. Model yang sudah terlatih tidak bisa dilupakan,
  itu tertulis jujur di surat persetujuan.
