# Rencana suara hidup Laras

Tujuan: Laras terdengar hidup seperti ElevenLabs khusus Bahasa Indonesia,
tanpa kehilangan keunggulan CPU dan milik sendiri. Ukuran keberhasilan
adalah uji dengar buta MOS dan pilihan paksa lawan ElevenLabs di kalimat
yang sama, bukan WER. WER set sulit sudah 2,72 persen mean.

## Diagnosis

Model sekarang dilatih dari LEMAS, percakapan dan siaran YouTube 16 kHz.
UTMOS 2,68 lawan 4,36 model Inggris. Jeda antar kalimat tetap 0,12 detik.
Kloning meratakan gaya pembicara. Tiga hal itu yang membuat datar:
data tidak ekspresif, audio terbatas pita, prosodi tidak bisa diarahkan.

## Dataset ekspresif yang ada, hasil cek 30 Desember 2026

- INESCO, Indonesian Expressive Speech Corpus: 600 kalimat, 2.400 berkas,
  sekitar 3 jam, emosi senang marah sedih, MOS minimal 3,5. Publik untuk
  riset dan pendidikan. Kecil, tapi ini satu-satunya korpus ekspresif
  Indonesia yang memang dibuat untuk sintesis emosi.
- IndoWaveSentiment: 10 aktor, 5 emosi, satu kalimat diulang. Lisensi
  CC BY-NC. Berguna untuk label dan uji, terlalu kecil untuk latih.
- Maleo Emotion Audio: klip 3 detik 7 emosi untuk klasifikasi.
- Common Voice Indonesia: CC0, 48 kHz, tapi bacaan datar dan kecil.
- SpeechDataAI conversational: 2.000 jam komersial 65 dolar per jam.
  Bukan jalur kita.

Kesimpulan: tidak ada dataset ekspresif Indonesia besar yang bebas.
Data harus dibuat, dan itu justru paritnya. Siapa yang punya data
ekspresif Indonesia bersih punya produknya.

## Fase A, kemenangan cepat tanpa latih, 1 minggu

1. Sapu temperature dan guidance di 20 kalimat ekspresif, dengar buta,
   pilih titik paling hidup yang WER-nya tidak rusak.
2. Jeda manusiawi: jeda bervariasi dari tanda baca dan panjang kalimat,
   bukan tetap 0,12 detik. Koma pendek, titik lebih panjang, paragraf
   paling panjang, dengan variasi acak kecil yang terkunci seed.
3. Penekanan kata: kata yang ditebalkan pengguna dipecah jadi kalimat
   sendiri atau diberi koma di sekelilingnya, diukur dengan dengar buta.
4. Referensi suara: pandu pengguna merekam 30 sampai 60 detik ekspresif
   48 kHz, bukan 10 detik datar. Potong otomatis ke segmen terbaik.

Gerbang: MOS buta naik terhadap baseline, WER set sulit tidak memburuk.

## Fase B, data ekspresif sendiri, 2 sampai 4 minggu

1. Rekam 5 sampai 10 pembicara Indonesia, izin tertulis untuk latih dan
   rilis model, masing-masing 1 sampai 2 jam: narasi, dialog, emosi
   senang sedih marah terkejut, bisik, tawa pendek, angka dan nama.
   Mikrofon dan ruangan senyap, 48 kHz.
2. Naskah fonetis seimbang plus kalimat kaya nama dan kata berimbuhan,
   karena itu kelemahan terukur model sekarang.
3. Transkrip diverifikasi manusia, alignment otomatis, filter kualitas
   yang sama dengan LEMAS.
4. Campur dengan LEMAS dan Common Voice supaya tidak lupa bahasa umum.
   INESCO masuk sebagai data emosi tambahan bila lisensinya cocok untuk
   rilis, dicek tertulis sebelum dipakai.

Target awal 10 sampai 20 jam bersih. Itu kecil dibanding 502 jam LEMAS,
tapi data ekspresif bersih menggerakkan prosodi lebih dari data datar
dalam jumlah besar.

## Fase C, latih di Kaggle GPU

1. Teacher dari model Indonesia sekarang, bukan dari Inggris, supaya
   artikulasi yang sudah bagus tidak hilang.
2. Tag emosi masuk kosakata: [senang] [sedih] [marah] [terkejut]
   [bisik] [serius]. Setiap utterance data ekspresif diberi tag, data
   datar diberi [netral] atau tanpa tag.
3. Kosakata naik ke 8.000 sekalian bila fertilitas Fase 1 membuktikan
   perlu. Satu latih menyelesaikan dua hal.
4. Student distilasi 6 layer seperti resep yang terbukti, checkpoint
   per 10.000 step disalin keluar Kaggle tiap sesi.
5. Decoder Mimi disesuaikan dengan audio 48 kHz supaya batas pita
   16 kHz lepas, pola yang dipakai model Jepang.

## Fase D, bukti

1. Uji dengar buta 30 kalimat: Laras lama, Laras baru, ElevenLabs.
   Penilai Indonesia, pilihan paksa dan MOS, urutan acak.
2. WER set sulit 300 tidak boleh memburuk dari baseline 2,72 persen.
3. RTF CPU tetap di bawah 0,5 dan byte pertama streaming tetap cepat.
4. Rilis hanya bila MOS naik dan pilihan paksa lawan ElevenLabs
   menyempit secara terukur. Angka diterbitkan apa adanya.

## Yang tidak dilakukan

Melatih dari keluaran ElevenLabs atau TTS komersial lain. Itu melanggar
ketentuan mereka dan meracuni lisensi Laras. Suara orang tanpa izin
tertulis juga tidak masuk data, sejalan ETHICS.md.
