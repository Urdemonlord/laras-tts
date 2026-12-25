# Peta Aplikasi Laras TTS

Tanggal: 19 Desember 2026
Path checkout: `~/workspace/laras-sandbox`

Catatan: ini repo Laras TTS asli, remote `Urdemonlord/laras-tts`,
`Cargo.toml` paket `laras` 0.2.1, engine TTS Bahasa Indonesia CPU-first
self-hosted. Server VPS mati atas perintah Arya, peta ini hanya source lokal.

| Layar/Route | Seksi/tombol utama | File pemilik |
|---|---|---|
| Landing | Hero Laras, Tiga cara satu mesin suara, Dengar dulu, Dibuat untuk dijalankan sendiri, Ambil paketnya, Dari terminal, Empat rute saja, Batas yang perlu kamu tahu | `landing/index.html` |
| Demo web (`/` di server) | Kotak teks, tombol Buat suara, Salin sebagai curl, status, pemutar audio | `demo/index.html` |
| Desktop, panel utama | Status, kotak teks, tombol buat suara, hitung karakter, hasil dan pemutar, simpan hasil, buka folder | `desktop/ui/index.html`, `desktop/ui/app.js` |
| Desktop, pengaturan | Panel setup, jalur models, jalur suara referensi, tombol muat, info CPU | `desktop/ui/index.html`, `desktop/ui/app.js` |

Gaya desktop: `desktop/ui/gaya.css`. Shell desktop Tauri:
`desktop/src-tauri/src/main.rs`.

## Backend/API

Server HTTP Rust (Axum) di `src/main.rs`, rute:

- `GET /` halaman demo, `GET /health`, `GET /normalize`
- `POST /tts`, `POST /tts/stream`

Mesin: `src/lib.rs`, `src/native.rs`, `src/onnx/`, `src/lang/`,
`src/level.rs`, `src/asr.rs`. Worker Python lama: `worker.py`,
logika murninya di `logika_worker.py`, tesnya `test_logika_worker.py`.
Contoh panggilan: `examples/curl.sh`, `examples/stream.sh`.

Aturan: agent yang mengubah UI wajib memperbarui peta ini di perubahan yang sama.
