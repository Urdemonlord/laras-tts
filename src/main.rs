//! laras — engine TTS Bahasa Indonesia, CPU-first, dengan kloning suara.
//!
//! Tanggung jawab (semua di Rust):
//!   * normalisasi teks lewat profil bahasa (`src/lang/`)
//!   * cache hasil berdasarkan hash teks + voice + takes
//!   * sintesis lewat backend native ONNX Runtime (fitur `onnx`)
//!
//! Dengan `--features onnx` tidak ada proses Python sama sekali: model dimuat
//! sekali ke dalam proses ini, lalu `takes` kandidat digenerate dan yang
//! terbaik dipilih tanpa ASR (medoid di ruang latent).
//!
//! Tanpa fitur `onnx`, build tetap jalan memakai `worker.py` sebagai backend
//! cadangan supaya kontrak HTTP bisa diuji tanpa runtime ONNX.

// Modul yang sama dipakai oleh pustaka `laras` (lihat `src/lib.rs`), supaya
// gateway HTTP dan aplikasi desktop berbagi satu jalur sintesis.
use laras::lang;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[cfg(feature = "onnx")]
use laras::native;

#[cfg(feature = "asr")]
use laras::asr;

// --------------------------------------------------------------- backend

#[cfg(not(feature = "onnx"))]
mod worker {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

    pub struct Worker {
        // Handle proses worker, disimpan selama server hidup.
        _child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
    }

    impl Worker {
        pub fn spawn(python: &str, script: &str, envs: &[(&str, String)]) -> Self {
            let mut cmd = Command::new(python);
            cmd.arg(script)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            for (k, v) in envs {
                cmd.env(k, v);
            }
            let mut child = cmd.spawn().expect("gagal spawn worker");
            let stdin = child.stdin.take().expect("stdin worker");
            let mut stdout = BufReader::new(child.stdout.take().expect("stdout worker"));
            let mut hello = String::new();
            if matches!(stdout.read_line(&mut hello), Ok(n) if n > 0) {
                eprintln!("worker siap: {}", hello.trim());
            }
            Self {
                _child: child,
                stdin,
                stdout,
            }
        }

        /// Kirim satu permintaan; kembalikan (path, durasi, wer).
        pub fn synth(
            &mut self,
            key: &str,
            text: &str,
            ref_wav: &str,
            takes: u32,
        ) -> Result<(String, Option<f64>, Option<f64>), String> {
            let payload = serde_json::json!({
                "id": key, "text": text, "ref": ref_wav, "takes": takes,
            });
            let mut line = payload.to_string();
            line.push('\n');
            self.stdin
                .write_all(line.as_bytes())
                .and_then(|_| self.stdin.flush())
                .map_err(|e| format!("worker tidak bisa ditulis: {e}"))?;

            let mut resp = String::new();
            match self.stdout.read_line(&mut resp) {
                Ok(0) => return Err("worker mati".into()),
                Ok(_) => {}
                Err(e) => return Err(format!("baca worker gagal: {e}")),
            }
            let v: serde_json::Value = serde_json::from_str(resp.trim())
                .map_err(|e| format!("respons worker bukan JSON: {e}: {resp}"))?;
            if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
                let err = v.get("err").and_then(|x| x.as_str()).unwrap_or("unknown");
                return Err(format!("worker error: {err}"));
            }
            Ok((
                v.get("path").and_then(|x| x.as_str()).unwrap_or("").into(),
                v.get("dur").and_then(|x| x.as_f64()),
                v.get("wer").and_then(|x| x.as_f64()),
            ))
        }
    }
}

// Varian `Uji` (hanya saat tes) jauh lebih kecil dari `Native`, jadi clippy
// memperingatkan selisih ukuran yang tidak pernah muncul di build rilis.
#[cfg_attr(test, allow(clippy::large_enum_variant))]
enum Backend {
    #[cfg(feature = "onnx")]
    Native(native::Native),
    #[cfg(not(feature = "onnx"))]
    Worker(worker::Worker),
    /// Hanya dipakai tes: rute HTTP bisa diuji tanpa memuat model 438 MB.
    #[cfg(test)]
    Uji,
}

struct Synth {
    dur: f64,
    wer: Option<f64>,
    take: Option<usize>,
    /// Jumlah potongan kalimat (>1 kalau teks dipecah).
    chunks: Option<usize>,
    /// Jumlah take yang benar-benar dipakai.
    takes: Option<u32>,
}

impl Backend {
    /// Sintesis ke `out`, kembalikan metadata.
    fn synth(
        &mut self,
        key: &str,
        text: &str,
        ref_wav: &str,
        takes: u32,
        out: &std::path::Path,
    ) -> Result<Synth, String> {
        match self {
            #[cfg(feature = "onnx")]
            Backend::Native(n) => {
                let _ = key;
                let (dur, take, _score) = n
                    .synth_to(text, ref_wav, takes as usize, out)
                    .map_err(|e| format!("sintesis gagal: {e:#}"))?;
                Ok(Synth {
                    dur,
                    wer: None,
                    take: Some(take),
                    chunks: None,
                    takes: Some(takes),
                })
            }
            #[cfg(not(feature = "onnx"))]
            Backend::Worker(w) => {
                let (path, dur, wer) = w.synth(key, text, ref_wav, takes)?;
                std::fs::copy(&path, out).map_err(|e| format!("salin wav gagal: {e}"))?;
                Ok(Synth {
                    dur: dur.unwrap_or(0.0),
                    wer,
                    take: None,
                    chunks: None,
                    takes: Some(takes),
                })
            }
            #[cfg(test)]
            Backend::Uji => {
                let _ = (key, text, ref_wav, takes, out);
                Err("backend uji: tidak ada model".to_string())
            }
        }
    }

    fn asr_aktif(&self) -> bool {
        match self {
            #[cfg(feature = "onnx")]
            Backend::Native(n) => n.asr_aktif(),
            #[cfg(not(feature = "onnx"))]
            Backend::Worker(_) => env_or("USE_ASR", "1") == "1",
            #[cfg(test)]
            Backend::Uji => false,
        }
    }

    fn describe(&self) -> serde_json::Value {
        match self {
            #[cfg(feature = "onnx")]
            // Health terbuka tanpa token: jangan bocorkan path model,
            // path voice, atau pid proses ke siapa pun yang bertanya.
            Backend::Native(n) => serde_json::json!({
                "kind": "onnx-native",
                "asr": n.asr_aktif(),
            }),
            #[cfg(not(feature = "onnx"))]
            Backend::Worker(_w) => serde_json::json!({
                "kind": "python-worker",
            }),
            #[cfg(test)]
            Backend::Uji => serde_json::json!({ "kind": "uji" }),
        }
    }
}

struct AppState {
    backend: Mutex<Backend>,
    cache_dir: PathBuf,
    ref_wav: String,
    /// Satu-satunya direktori asal voice dari permintaan (VOICE_DIR,
    /// bawaan: direktori REF_WAV). Voice permintaan hanya nama berkas
    /// di sini, bukan path bebas.
    voice_dir: PathBuf,
    takes: u32,
    /// Pecah teks per kalimat sebelum sintesis (CHUNK=0 mematikan).
    /// Hanya backend native (fitur `onnx`): tanpa fitur itu tidak ada
    /// penyambung wav, jadi teks selalu satu panggilan ke worker dan
    /// seluruh `CHUNK_*` tidak berpengaruh.
    chunk: bool,
    /// Jumlah take per kalimat saat teks dipecah (CHUNK_TAKES).
    chunk_takes: u32,
    /// Batas take per kalimat saat WER take pertama di atas ambang
    /// (CHUNK_RETRY). Hanya berlaku kalau ASR aktif: kalimat yang sudah
    /// bagus berhenti di take pertama, yang jelek saja yang diulang.
    chunk_retry: u32,
    /// Apakah backend menilai take dengan ASR (WER).
    asr_aktif: bool,
    /// Ambang WER berhenti awal (ASR_ACCEPT). Ikut kunci cache: hasil dari
    /// ambang lain tidak boleh dipakai lagi seolah ambang ini yang jalan.
    asr_accept: f32,
    /// Di bawah jumlah kata ini, teks tidak dipecah (CHUNK_MIN_WORDS).
    chunk_min_words: usize,
    /// Target loudness LUFS; 0 = jangan dinormalkan (LOUDNESS).
    loudness: f32,
    /// Batas puncak dBFS setelah normalisasi (PEAK_DB).
    peak_db: f32,
    /// Nama preset gaya dari env GAYA, kosong kalau tidak diisi. Ikut
    /// kunci cache apa adanya: energik dan senang angkanya sama, tapi
    /// referensi yang dipakai operator bisa beda, jadi hasil cache
    /// tidak boleh tertukar antar preset.
    gaya: String,
    /// Temperature efektif: preset GAYA, ditimpa TEMP kalau valid.
    /// Hanya backend native yang memakainya. Tetap ikut kunci cache
    /// juga di backend worker.py: akibatnya hanya cache miss ekstra
    /// saat TEMP/GAYA diganti, tidak pernah audio salah sajian.
    temperature: f32,
    /// Tempo efektif: preset GAYA, ditimpa TEMPO kalau di rentang
    /// 0,5 sampai 2,0 dan finite. Ikut kunci cache.
    tempo: f32,
    /// Slot sintesis paralel (MAX_CONCURRENT); sisanya menunggu di antrean.
    antrean: Arc<Semaphore>,
    /// Berapa lama boleh menunggu slot sebelum dijawab 429 (QUEUE_WAIT).
    tunggu_antrean: Duration,
    lang: &'static dyn lang::Lang,
}

// ---------------------------------------------------------------- penjaga
//
// Pengaman runtime: siapa yang boleh memanggil, seberapa sering, berapa lama,
// dan berapa banyak yang boleh menunggu sekaligus. Semuanya opsional supaya
// pemakaian di localhost tetap tanpa gesekan, tapi tersedia begitu port-nya
// dibuka ke jaringan.

/// Batas laju per klien dengan jendela tetap 60 detik.
struct Laju {
    batas: u32,
    jendela: Duration,
    isi: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Laju {
    fn baru(batas: u32) -> Self {
        Self {
            batas,
            jendela: Duration::from_secs(60),
            isi: Mutex::new(HashMap::new()),
        }
    }

    /// `Ok(())` = boleh lewat; `Err(detik)` = tolak dan sebut sisa waktunya.
    fn izinkan(&self, kunci: &str) -> Result<(), u64> {
        let mut isi = self.isi.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        // Jangan biarkan peta tumbuh tanpa batas kalau kliennya banyak.
        if isi.len() > 4096 {
            isi.retain(|_, (t, _)| now.duration_since(*t) < self.jendela);
        }
        let e = isi.entry(kunci.to_string()).or_insert((now, 0));
        let lewat = now.duration_since(e.0);
        if lewat >= self.jendela {
            *e = (now, 1);
            return Ok(());
        }
        if e.1 >= self.batas {
            return Err(self.jendela.saturating_sub(lewat).as_secs().max(1));
        }
        e.1 += 1;
        Ok(())
    }
}

#[derive(Clone)]
struct Penjaga {
    token: Option<String>,
    laju: Option<Arc<Laju>>,
    batas_waktu: Duration,
    batas_body: usize,
}

/// Batas laju bawaan (permintaan per menit per klien) saat bind terbuka
/// ke jaringan dan RATE_LIMIT tidak diisi atau diisi 0.
const LAJU_BAWAAN_PUBLIK: u32 = 30;

/// Bind hanya untuk mesin ini sendiri? Hostname selain localhost dan
/// alamat yang tidak bisa diurai dianggap terbuka: gagal tertutup.
fn bind_loopback(bind: &str) -> bool {
    let host = bind.trim().trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

impl Penjaga {
    /// Susun penjaga dari nilai yang sudah dibaca. Bind non-loopback
    /// wajib token dan wajib batas laju: tanpa token server menolak
    /// start, bukan sekadar memberi peringatan. Bind loopback tetap
    /// tanpa gesekan untuk dev lokal.
    fn dari_nilai(
        bind: &str,
        token: Option<String>,
        rate_limit: Option<u32>,
        batas_waktu: Duration,
        batas_body: usize,
    ) -> Result<Self, String> {
        let lokal = bind_loopback(bind);
        if !lokal && token.is_none() {
            return Err(format!(
                "BIND={bind} bukan loopback tapi LARAS_TOKEN kosong: \
                 server menolak start. Set LARAS_TOKEN, atau bind ke 127.0.0.1 \
                 untuk pemakaian lokal saja."
            ));
        }
        let laju = match rate_limit {
            Some(n) if n > 0 => Some(Arc::new(Laju::baru(n))),
            // Terbuka ke jaringan: batas laju tidak boleh mati, termasuk
            // kalau RATE_LIMIT sengaja diisi 0.
            _ if !lokal => Some(Arc::new(Laju::baru(LAJU_BAWAAN_PUBLIK))),
            _ => None,
        };
        Ok(Self {
            token,
            laju,
            batas_waktu,
            batas_body,
        })
    }

    fn dari_env(bind: &str) -> Result<Self, String> {
        let token = match std::env::var("LARAS_TOKEN") {
            Ok(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
            _ => None,
        };
        let rate_limit = std::env::var("RATE_LIMIT")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok());
        let batas_waktu = Duration::from_secs(env_angka("REQUEST_TIMEOUT", 300u64).max(1));
        let batas_body = env_angka("MAX_BODY_KB", 64usize).max(1) * 1024;
        Self::dari_nilai(bind, token, rate_limit, batas_waktu, batas_body)
    }
}

/// Bandingkan dua string tanpa membocorkan isi lewat waktu eksekusi.
fn sama_konstan(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut beda = 0u8;
    for i in 0..a.len() {
        beda |= a[i] ^ b[i];
    }
    beda == 0
}

/// Klien mana yang sedang memanggil, untuk kunci batas laju.
///
/// `X-Forwarded-For` hanya dipercaya kalau koneksi socket datang dari
/// loopback, yaitu reverse proxy di mesin yang sama. Yang dipakai entri
/// terakhir: proxy tepercaya menempelkan alamat klien yang ia lihat di
/// ujung, sedangkan entri awal bisa dititipkan penyerang lewat proxy
/// yang menambahkan (append), bukan menimpa. Koneksi langsung dari
/// jaringan tidak bisa memalsukan kunci lajunya lewat header ini.
fn kunci_klien(req: &Request) -> String {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    if peer.map(|ip| ip.is_loopback()).unwrap_or(false) {
        if let Some(ip) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return ip.to_string();
        }
    }
    peer.map(|ip| ip.to_string())
        .unwrap_or_else(|| "tak-dikenal".to_string())
}

async fn cek_token(State(p): State<Penjaga>, req: Request, next: Next) -> Response {
    let Some(token) = p.token.as_deref() else {
        return next.run(req).await;
    };
    // Healthcheck container dan halaman depan harus tetap terbuka: halaman
    // statis tidak memakai CPU, dan tanpa ini pengunjung cuma melihat 401.
    // Sintesis tetap butuh token.
    if matches!(req.uri().path(), "/" | "/health") {
        return next.run(req).await;
    }
    let dikirim = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if sama_konstan(dikirim, token) {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "butuh header Authorization: Bearer <token>\n",
        )
            .into_response()
    }
}

async fn cek_laju(State(p): State<Penjaga>, req: Request, next: Next) -> Response {
    let Some(laju) = p.laju.as_ref() else {
        return next.run(req).await;
    };
    if matches!(req.uri().path(), "/" | "/health") {
        return next.run(req).await;
    }
    match laju.izinkan(&kunci_klien(&req)) {
        Ok(()) => next.run(req).await,
        Err(detik) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, detik.to_string())],
            "terlalu banyak permintaan\n",
        )
            .into_response(),
    }
}

/// Batas waktu hanya mencakup sampai header respons siap; body yang mengalir
/// (`/tts/stream`) tidak dipotong di tengah jalan.
async fn batas_waktu(State(p): State<Penjaga>, req: Request, next: Next) -> Response {
    match tokio::time::timeout(p.batas_waktu, next.run(req)).await {
        Ok(r) => r,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            "permintaan melebihi batas waktu\n",
        )
            .into_response(),
    }
}

/// Alasan permintaan tidak mendapat slot. Dibuat kecil dan terpisah dari
/// `Response` supaya `Result`-nya tidak membengkak di setiap titik panggil.
#[derive(Debug)]
struct AntreanPenuh {
    status: StatusCode,
    pesan: &'static str,
    retry_after: Option<u64>,
}

impl AntreanPenuh {
    fn jadi_response(self) -> Response {
        let mut res = (self.status, self.pesan).into_response();
        if let Some(detik) = self.retry_after {
            if let Ok(v) = detik.to_string().parse() {
                res.headers_mut().insert(header::RETRY_AFTER, v);
            }
        }
        res
    }
}

/// Ambil satu slot sintesis. Kalau antrean penuh sampai `tunggu` habis,
/// jawab 429 supaya klien tahu harus mencoba lagi — bukan menggantung.
async fn ambil_izin(
    antrean: &Arc<Semaphore>,
    tunggu: Duration,
) -> Result<OwnedSemaphorePermit, AntreanPenuh> {
    match tokio::time::timeout(tunggu, Arc::clone(antrean).acquire_owned()).await {
        Ok(Ok(izin)) => Ok(izin),
        Ok(Err(_)) => Err(AntreanPenuh {
            status: StatusCode::SERVICE_UNAVAILABLE,
            pesan: "antrean ditutup\n",
            retry_after: None,
        }),
        Err(_) => Err(AntreanPenuh {
            status: StatusCode::TOO_MANY_REQUESTS,
            pesan: "antrean sintesis penuh, coba lagi\n",
            retry_after: Some(5),
        }),
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_angka<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn hash_key(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(&h.finalize()[..12])
}

/// Preset gaya: (temperature, tempo). Satu sumber kebenaran untuk
/// semua preset. Angka emosi adalah titik awal dari uji referensi
/// INESCO penutur fyat per emosi dengan preset energik 1 Jan 2027:
/// emosinya terbaca dari referensi, preset hanya mengatur
/// temperature dan tempo. Tanpa preset yang dikenal, bawaan Params
/// temperature 0,35 dan tempo 1,0.
fn preset_gaya(nama: &str) -> Option<(f32, f32)> {
    match nama {
        "energik" | "senang" => Some((0.40, 0.95)),
        "marah" => Some((0.40, 1.0)),
        "sedih" => Some((0.30, 0.90)),
        _ => None,
    }
}

/// Temperature efektif: TEMP yang finite menimpa preset, nilai rusak
/// atau tidak finite jatuh ke preset/bawaan.
fn temperature_efektif(gaya: &str, temp_env: Option<&str>) -> f32 {
    let bawaan = preset_gaya(gaya).map_or(0.35, |(temp, _)| temp);
    temp_env
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(bawaan)
}

/// Tempo efektif: TEMPO menimpa preset hanya kalau finite dan di
/// rentang 0,5 sampai 2,0. Di luar itu jatuh ke bawaan gaya.
fn tempo_efektif(gaya: &str, tempo_env: Option<&str>) -> f32 {
    let bawaan = preset_gaya(gaya).map_or(1.0, |(_, tempo)| tempo);
    tempo_env
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (0.5..=2.0).contains(v))
        .unwrap_or(bawaan)
}

/// Kunci cache hasil sintesis. Mode potongan ikut dihitung: teks yang
/// disintesis utuh dan teks yang dipecah per kalimat menghasilkan audio
/// berbeda, padahal jatah take-nya bisa sama (teks utuh memakai `TAKES`,
/// potongan dengan ASR naik ke `CHUNK_RETRY`, bawaannya sama-sama 3).
/// Tanpa mode di kunci, mengganti `CHUNK`/`CHUNK_MIN_WORDS` lalu restart
/// menyajikan audio jalur lain dari cache. Konfigurasi ASR juga ikut:
/// take yang dipilih tanpa ASR, atau dengan ambang berhenti awal lain,
/// bukan hasil yang sama. Tanpa ASR ambangnya tidak berpengaruh, jadi
/// tidak dihitung. Gaya, temperature efektif, dan tempo efektif
/// selalu ikut: mengganti preset atau TEMP/TEMPO lalu restart tidak
/// boleh menyajikan audio konfigurasi lama. Di backend worker.py
/// temperature tidak diteruskan ke worker, tapi tetap dihitung di
/// sini supaya satu aturan berlaku di kedua backend; harganya hanya
/// cache miss ekstra, bukan audio yang salah.
#[allow(clippy::too_many_arguments)]
fn kunci_cache(
    text: &str,
    ref_wav: &str,
    takes: u32,
    dipecah: bool,
    asr_aktif: bool,
    asr_accept: f32,
    gaya: &str,
    temperature: f32,
    tempo: f32,
) -> String {
    let mode = if dipecah { "pecah" } else { "utuh" };
    let gaya = format!(
        "gaya={gaya}|temp={}|tempo={}",
        temperature.to_bits(),
        tempo.to_bits()
    );
    if asr_aktif {
        hash_key(&format!(
            "{text}|{ref_wav}|{takes}|{mode}|{gaya}|asr|{}",
            asr_accept.to_bits()
        ))
    } else {
        hash_key(&format!("{text}|{ref_wav}|{takes}|{mode}|{gaya}"))
    }
}

fn wav_response(bytes: Vec<u8>, cached: bool, s: Option<&Synth>) -> Response {
    let mut b = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-cache", if cached { "hit" } else { "miss" });
    if let Some(s) = s {
        if s.dur > 0.0 {
            b = b.header("x-duration", format!("{:.2}", s.dur));
        }
        if let Some(w) = s.wer {
            b = b.header("x-wer", format!("{w:.3}"));
        }
        if let Some(t) = s.take {
            b = b.header("x-take", t.to_string());
        }
        if let Some(c) = s.chunks {
            b = b.header("x-chunks", c.to_string());
        }
        if let Some(t) = s.takes {
            b = b.header("x-takes", t.to_string());
        }
    }
    b.body(axum::body::Body::from(bytes)).unwrap()
}

#[derive(Deserialize)]
struct TtsReq {
    text: String,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    takes: Option<u32>,
}

/// Ekstensi berkas referensi suara yang diterima sebagai voice.
const EKSTENSI_VOICE: [&str; 5] = ["wav", "mp3", "m4a", "ogg", "flac"];

/// Selesaikan nama voice dari permintaan menjadi path berkas.
///
/// Voice hanya nama berkas di dalam `voice_dir` (boleh tanpa ekstensi),
/// bukan path: separator, path absolut, dan `..` ditolak, dan berkas
/// hasil akhir harus benar-benar tinggal di direktori itu sesudah
/// symlink diurai. Nama boleh berisi spasi dan unicode, sama seperti
/// nama berkas di disk; yang menjaga keamanan adalah cek parent
/// canonical di bawah, bukan daftar karakter. Semua kegagalan dijawab
/// sama supaya respons tidak jadi oracle keberadaan berkas di
/// filesystem server.
fn selesaikan_voice(voice_dir: &std::path::Path, nama: &str) -> Result<PathBuf, String> {
    let tolak = || "voice tidak dikenal".to_string();
    let nama = nama.trim();
    if nama.is_empty()
        || nama.starts_with('.')
        || nama.contains('/')
        || nama.contains('\\')
        || nama.chars().any(|c| c.is_control())
        || nama.contains("..")
    {
        return Err(tolak());
    }
    let dir = voice_dir.canonicalize().map_err(|_| tolak())?;
    // Dengan ekstensi: nama berkas persis. Tanpa ekstensi: coba tiap
    // ekstensi yang diterima, urutan tetap.
    let calon: Vec<PathBuf> = match nama.rsplit_once('.') {
        Some((_, ext)) if EKSTENSI_VOICE.contains(&ext.to_ascii_lowercase().as_str()) => {
            vec![dir.join(nama)]
        }
        Some(_) => return Err(tolak()),
        None => EKSTENSI_VOICE
            .iter()
            .map(|ext| dir.join(format!("{nama}.{ext}")))
            .collect(),
    };
    for c in calon {
        if let Ok(nyata) = c.canonicalize() {
            if nyata.parent() == Some(dir.as_path()) && nyata.is_file() {
                return Ok(nyata);
            }
        }
    }
    Err(tolak())
}

/// Voice untuk satu permintaan: kosong berarti referensi bawaan operator
/// (REF_WAV, dipercaya karena operator yang memasang), terisi berarti
/// nama dari allowlist direktori voice.
fn voice_permintaan(st: &AppState, voice: Option<String>) -> Result<String, String> {
    match voice {
        None => Ok(st.ref_wav.clone()),
        Some(nama) => {
            selesaikan_voice(&st.voice_dir, &nama).map(|p| p.to_string_lossy().into_owned())
        }
    }
}

async fn normalize_handler(
    State(st): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    let text = q.get("text").cloned().unwrap_or_default();
    Json(serde_json::json!({
        "input": text,
        "normalized": st.lang.normalize(&text),
        "prepared": st.lang.prepare(&text),
        "lang": st.lang.code(),
    }))
    .into_response()
}

/// Susunan rute + pengaman. Dipakai `main` dan tes, jadi tes HTTP benar-benar
/// menguji urutan layer yang dipakai di produksi.
fn bangun_router(state: Arc<AppState>, penjaga: Penjaga) -> Router {
    // Token paling luar: permintaan tanpa token tidak menghabiskan jatah laju.
    // `health` dikecualikan di dalam middleware supaya healthcheck tetap jalan.
    Router::new()
        .route("/", get(halaman_demo))
        .route("/health", get(health))
        .route("/normalize", get(normalize_handler))
        .route("/tts", post(tts))
        .route("/tts/stream", post(tts_stream))
        .with_state(state)
        .layer(DefaultBodyLimit::max(penjaga.batas_body))
        .layer(middleware::from_fn_with_state(penjaga.clone(), batas_waktu))
        .layer(middleware::from_fn_with_state(penjaga.clone(), cek_laju))
        .layer(middleware::from_fn_with_state(penjaga, cek_token))
}

/// Halaman depan: satu kotak teks dan tombol putar. Berkasnya di `demo/`,
/// ikut dikompilasi ke binary supaya image tidak perlu menyajikan direktori.
async fn halaman_demo() -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        include_str!("../demo/index.html"),
    )
        .into_response()
}

async fn health(State(st): State<Arc<AppState>>) -> Response {
    let backend = st.backend.lock().map(|b| b.describe()).unwrap_or_default();
    Json(serde_json::json!({
        "ok": true,
        "engine": "laras",
        "version": env!("CARGO_PKG_VERSION"),
        "backend": backend,
        "lang": st.lang.code(),
        "takes": st.takes,
        "chunk": st.chunk,
        "chunk_takes": st.chunk_takes,
        "chunk_retry": st.chunk_retry,
        "asr_aktif": st.asr_aktif,
        "chunk_min_words": st.chunk_min_words,
        "loudness": st.loudness,
        "peak_db": st.peak_db,
        "gaya": st.gaya,
        "temperature": st.temperature,
        "tempo": st.tempo,
    }))
    .into_response()
}

/// Jeda antar kalimat yang bervariasi seperti manusia, bukan tetap.
/// Titik memberi jeda lebih panjang dari koma, tanda tanya paling panjang,
/// dan ada variasi kecil deterministik dari isi kalimat sebelumnya supaya
/// ritmenya tidak metronom tapi hasil cache tetap sama.
fn jeda_detik(kalimat_sebelumnya: &str) -> f32 {
    let s = kalimat_sebelumnya.trim_end();
    let dasar = if s.ends_with('?') {
        0.42
    } else if s.ends_with('.') || s.ends_with('!') {
        0.32
    } else if s.ends_with(',') || s.ends_with(';') || s.ends_with(':') {
        0.18
    } else {
        0.25
    };
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let variasi = ((h % 100) as f32 / 100.0 - 0.5) * 0.12;
    (dasar + variasi).clamp(0.12, 0.55)
}

/// Regangkan tempo: interpolasi linear pada sampel. tempo 0,95 = 5 persen
/// lebih lambat, resep energik natural pilihan Arya 31 Dec 2026
/// (temperature 0,40, tempo 0,95, referensi energik).
/// Hanya jalur onnx yang memanggilnya; tanpa gerbang cfg ini, build
/// default gagal clippy dead_code dan CI rust merah di main.
#[cfg(any(feature = "onnx", test))]
fn atur_tempo(sampel: &[f32], tempo: f32) -> Vec<f32> {
    if (tempo - 1.0).abs() < 0.001 || sampel.is_empty() {
        return sampel.to_vec();
    }
    let n = (sampel.len() as f32 / tempo) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f32 * tempo;
            let j = pos as usize;
            let frac = pos - j as f32;
            let a = sampel[j.min(sampel.len() - 1)];
            let b = sampel[(j + 1).min(sampel.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

/// Terapkan tempo lalu normalisasi loudness pada sampel satu
/// potongan. Dipakai jalur /tts (satu kalimat maupun gabungan) dan
/// tiap potongan /tts/stream, supaya tempo berlaku di semua jalur,
/// bukan hanya gabungan banyak kalimat. Tempo 1,0 dan loudness 0
/// mengembalikan sampel apa adanya.
#[cfg(any(feature = "onnx", test))]
fn rapikan_sampel(sampel: &[f32], tempo: f32, loudness: f32, peak_db: f32) -> Vec<f32> {
    let mut x = atur_tempo(sampel, tempo);
    if loudness != 0.0 {
        laras::level::normalize(&mut x, 24_000.0, loudness, peak_db);
    }
    x
}

/// Jumlah sampel jeda antar kalimat pada stream. Jeda ikut diskalakan
/// tempo, sama seperti jeda di dalam gabungan /tts yang ikut
/// diregangkan atur_tempo: tempo 0,5 jedanya dua kali lebih panjang.
fn sampel_jeda(kalimat_sebelumnya: &str, tempo: f32) -> usize {
    (jeda_detik(kalimat_sebelumnya) / tempo * 24_000.0) as usize
}

/// Sambung beberapa wav jadi satu, dengan jeda manusiawi antar kalimat.
/// Tempo tidak diterapkan di sini: rapikan_sampel menerapkannya sekali
/// pada hasil gabungan, jeda antar kalimat ikut teregang, sama seperti
/// perilaku lama.
#[cfg(feature = "onnx")]
fn gabung_wav(bagian: &[PathBuf], teks: &[String], out: &std::path::Path) -> Result<(), String> {
    use laras::onnx::wav;
    let mut semua: Vec<f32> = Vec::new();
    for (i, p) in bagian.iter().enumerate() {
        let s = wav::read_mono(p).map_err(|e| format!("baca potongan: {e:#}"))?;
        if i > 0 {
            let jeda = vec![0.0f32; (jeda_detik(&teks[i - 1]) * 24_000.0) as usize];
            semua.extend_from_slice(&jeda);
        }
        semua.extend_from_slice(&s);
    }
    wav::write_mono(out, &semua).map_err(|e| format!("tulis gabungan: {e:#}"))
}

/// Jatah take untuk satu permintaan.
///
/// Teks utuh memakai jatah yang diminta. Teks yang dipecah memakai
/// `CHUNK_TAKES`, tapi kalau ASR aktif jatahnya naik ke `CHUNK_RETRY`:
/// backend berhenti di take pertama begitu WER di bawah `ASR_ACCEPT`,
/// jadi take tambahan hanya dibuat untuk kalimat yang jelek. Tanpa ASR
/// tidak ada yang bisa menilai, jadi jatah tidak dinaikkan.
fn hitung_takes(
    n_potongan: usize,
    diminta: u32,
    chunk_takes: u32,
    chunk_retry: u32,
    asr_aktif: bool,
) -> u32 {
    if n_potongan <= 1 {
        return diminta.clamp(1, 8);
    }
    let dasar = chunk_takes.clamp(1, 8);
    if asr_aktif {
        dasar.max(chunk_retry.clamp(1, 8))
    } else {
        dasar
    }
}

async fn tts(State(st): State<Arc<AppState>>, Json(req): Json<TtsReq>) -> Response {
    let text = st.lang.prepare(&req.text);
    if text.is_empty() {
        return (StatusCode::BAD_REQUEST, "teks kosong").into_response();
    }
    let ref_wav = match voice_permintaan(&st, req.voice) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let takes_diminta = req.takes.unwrap_or(st.takes).clamp(1, 8);

    // Teks pendek tidak dipecah: satu lintasan dengan best-of-N + seleksi ASR
    // masih murah, dan pemecahan justru mematikan seleksi.
    #[cfg(feature = "onnx")]
    let kata = text.split_whitespace().count();
    #[cfg(feature = "onnx")]
    let potongan: Vec<String> = if st.chunk && kata > st.chunk_min_words {
        lang::potong_kalimat(&text)
    } else {
        Vec::new()
    };
    #[cfg(not(feature = "onnx"))]
    let potongan: Vec<String> = Vec::new();

    // Teks yang dipecah memakai jatah take sendiri. Seleksi penuh per
    // kalimat membuat paragraf tiga kalimat jadi ~75 s, jadi take tambahan
    // hanya untuk kalimat yang WER-nya di atas ambang (lihat hitung_takes).
    let takes = hitung_takes(
        potongan.len(),
        takes_diminta,
        st.chunk_takes,
        st.chunk_retry,
        st.asr_aktif,
    );
    let key = kunci_cache(
        &text,
        &ref_wav,
        takes,
        potongan.len() > 1,
        st.asr_aktif,
        st.asr_accept,
        &st.gaya,
        st.temperature,
        st.tempo,
    );
    let cached_path = st.cache_dir.join(format!("{key}.wav"));

    if let Ok(bytes) = std::fs::read(&cached_path) {
        return wav_response(bytes, true, None);
    }

    // Slot diambil setelah cache dicek: permintaan yang sudah ada hasilnya
    // tidak perlu ikut mengantre di belakang sintesis yang berat.
    let _izin = match ambil_izin(&st.antrean, st.tunggu_antrean).await {
        Ok(izin) => izin,
        Err(tolak) => return tolak.jadi_response(),
    };

    // Sintesis memakan CPU penuh: jalankan di thread blocking, bukan di runtime.
    let st2 = Arc::clone(&st);
    let out = cached_path.clone();
    let text2 = text.clone();
    let ref2 = ref_wav.clone();
    let key2 = key.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut backend = st2
            .backend
            .lock()
            .map_err(|_| "backend poison".to_string())?;

        // Keluaran mentah sekitar −28 LUFS dengan puncak −10 dBFS. Naikkan ke
        // target loudness lalu batasi puncaknya, sekali di akhir supaya hasil
        // gabungan antar kalimat tetap rata.
        let rapikan = |s: Synth| -> Result<Synth, String> {
            #[cfg(feature = "onnx")]
            {
                // Tempo dan loudness sekali di akhir, untuk teks satu
                // kalimat maupun gabungan banyak kalimat.
                if st2.loudness == 0.0 && (st2.tempo - 1.0).abs() < 0.001 {
                    return Ok(s);
                }
                let x = laras::onnx::wav::read_mono(&out)
                    .map_err(|e| format!("baca wav untuk dirapikan: {e:#}"))?;
                let x = rapikan_sampel(&x, st2.tempo, st2.loudness, st2.peak_db);
                laras::onnx::wav::write_mono(&out, &x)
                    .map_err(|e| format!("tulis wav terrapikan: {e:#}"))?;
            }
            Ok(s)
        };

        if potongan.len() <= 1 {
            return backend
                .synth(&key2, &text2, &ref2, takes, &out)
                .and_then(rapikan);
        }

        // Banyak kalimat: sintesis satu per satu lalu disambung. Model kecil
        // sering tidak berhenti di titik pada paragraf panjang dan mengulang
        // kata di ujung; memecahnya menghilangkan itu.
        #[cfg(feature = "onnx")]
        {
            let mut bagian: Vec<PathBuf> = Vec::with_capacity(potongan.len());
            let mut total = 0.0;
            for (i, k) in potongan.iter().enumerate() {
                let tmp = st2.cache_dir.join(format!("{key2}.p{i}.wav"));
                match backend.synth(&format!("{key2}-{i}"), k, &ref2, takes, &tmp) {
                    Ok(s) => {
                        total += s.dur;
                        bagian.push(tmp);
                    }
                    Err(e) => {
                        for p in &bagian {
                            let _ = std::fs::remove_file(p);
                        }
                        return Err(e);
                    }
                }
            }
            let hasil = gabung_wav(&bagian, &potongan, &out);
            for p in &bagian {
                let _ = std::fs::remove_file(p);
            }
            hasil?;
            rapikan(Synth {
                dur: total,
                wer: None,
                take: None,
                chunks: Some(potongan.len()),
                takes: Some(takes),
            })
        }
        // Tanpa fitur `onnx` tidak ada cara menyambung wav: satu lintasan saja.
        #[cfg(not(feature = "onnx"))]
        {
            unreachable!("potongan kosong tanpa fitur onnx")
        }
    })
    .await;

    let synth = match res {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("tugas sintesis gagal: {e}"),
            )
                .into_response()
        }
    };

    match std::fs::read(&cached_path) {
        Ok(bytes) => wav_response(bytes, false, Some(&synth)),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("wav tidak terbaca: {e}"),
        )
            .into_response(),
    }
}

/// Header WAV 44 byte untuk aliran.
///
/// Ukuran total belum diketahui saat header dikirim, jadi `RIFF` dan `data`
/// diisi `0xFFFFFFFF`. Pemutar berbasis ffmpeg/mpv berhenti saat koneksi
/// ditutup; browser butuh `?fmt=pcm` karena `<audio>` menolak WAV tanpa
/// panjang pasti.
fn wav_header_stream() -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&u32::MAX.to_le_bytes()); // ukuran berkas: tak diketahui
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes()); // panjang blok fmt
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&1u16.to_le_bytes()); // mono
    h.extend_from_slice(&24_000u32.to_le_bytes());
    h.extend_from_slice(&48_000u32.to_le_bytes()); // byte/detik
    h.extend_from_slice(&2u16.to_le_bytes()); // byte per frame
    h.extend_from_slice(&16u16.to_le_bytes()); // bit per sampel
    h.extend_from_slice(b"data");
    h.extend_from_slice(&u32::MAX.to_le_bytes()); // ukuran data: tak diketahui
    h
}

/// Sampel float → PCM 16-bit little-endian.
///
/// Tanpa fitur `onnx` backend Python sudah mengirim PCM 16-bit, jadi fungsi
/// ini hanya dipakai jalur native.
#[cfg_attr(not(feature = "onnx"), allow(dead_code))]
fn pcm16(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

#[derive(Deserialize)]
struct StreamQuery {
    /// `pcm` = PCM mentah 24 kHz mono 16-bit (untuk browser/JS),
    /// selain itu WAV berukuran tak diketahui.
    #[serde(default)]
    fmt: Option<String>,
}

/// `POST /tts/stream` — audio mengalir per kalimat, bukan menunggu utuh.
///
/// Paragraf 4 kalimat yang butuh ±11 s dengan `/tts` mulai berbunyi pada
/// kalimat pertama (±1–2 s). Tiap potongan dinormalkan levelnya sendiri,
/// karena normalisasi gabungan baru bisa dihitung setelah semua potongan ada.
async fn tts_stream(
    State(st): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<StreamQuery>,
    Json(req): Json<TtsReq>,
) -> Response {
    use axum::body::Bytes;
    use tokio_stream::wrappers::ReceiverStream;

    let pcm_saja = q.fmt.as_deref() == Some("pcm");
    let text = st.lang.prepare(&req.text);
    if text.is_empty() {
        return (StatusCode::BAD_REQUEST, "teks kosong").into_response();
    }
    let ref_wav = match voice_permintaan(&st, req.voice) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let takes_diminta = req.takes.unwrap_or(st.takes).clamp(1, 8);

    #[cfg(feature = "onnx")]
    let potongan: Vec<String> = {
        let kata = text.split_whitespace().count();
        if st.chunk && kata > st.chunk_min_words {
            lang::potong_kalimat(&text)
        } else {
            vec![text.clone()]
        }
    };
    #[cfg(not(feature = "onnx"))]
    let potongan: Vec<String> = vec![text.clone()];

    let takes = hitung_takes(
        potongan.len(),
        takes_diminta,
        st.chunk_takes,
        st.chunk_retry,
        st.asr_aktif,
    );
    let n = potongan.len();
    let key = kunci_cache(
        &text,
        &ref_wav,
        takes,
        potongan.len() > 1,
        st.asr_aktif,
        st.asr_accept,
        &st.gaya,
        st.temperature,
        st.tempo,
    );
    let cached = st.cache_dir.join(format!("{key}.wav"));

    let tipe = if pcm_saja {
        "audio/L16;rate=24000;channels=1"
    } else {
        "audio/wav"
    };

    // Hasil utuh sudah ada: tidak ada yang perlu dialirkan.
    if let Ok(bytes) = std::fs::read(&cached) {
        let body = if pcm_saja && bytes.len() > 44 && &bytes[..4] == b"RIFF" {
            bytes[44..].to_vec()
        } else {
            bytes
        };
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, tipe)
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-cache", "hit")
            .header("x-stream", "0")
            .header("x-chunks", n.to_string())
            .body(axum::body::Body::from(body))
            .unwrap();
    }

    // Satu slot untuk seluruh aliran: potongan dikirim berurutan dan modelnya
    // memang cuma satu, jadi menahan slot sampai selesai itu jujur.
    let _izin = match ambil_izin(&st.antrean, st.tunggu_antrean).await {
        Ok(izin) => izin,
        Err(tolak) => return tolak.jadi_response(),
    };

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    let st2 = Arc::clone(&st);
    let key2 = key.clone();
    let ref2 = ref_wav.clone();
    let teks = potongan.clone();
    let n_chunks = n;

    tokio::task::spawn_blocking(move || {
        let kirim = |tx: &tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>,
                     b: Vec<u8>|
         -> bool { tx.blocking_send(Ok(Bytes::from(b))).is_ok() };

        if !pcm_saja && !kirim(&tx, wav_header_stream()) {
            return;
        }

        let mut backend = match st2.backend.lock() {
            Ok(b) => b,
            Err(_) => {
                let _ = tx.blocking_send(Err(std::io::Error::other("backend poison")));
                return;
            }
        };

        for (i, k) in teks.iter().enumerate() {
            let tmp = st2.cache_dir.join(format!("{key2}.s{i}.wav"));
            let hasil = backend.synth(&format!("{key2}-{i}"), k, &ref2, takes, &tmp);
            let bytes = match hasil {
                Ok(_) => {
                    #[cfg(feature = "onnx")]
                    {
                        let x = match laras::onnx::wav::read_mono(&tmp) {
                            Ok(x) => x,
                            Err(e) => {
                                let _ = std::fs::remove_file(&tmp);
                                let _ = tx.blocking_send(Err(std::io::Error::other(format!(
                                    "baca potongan: {e:#}"
                                ))));
                                return;
                            }
                        };
                        let x = rapikan_sampel(&x, st2.tempo, st2.loudness, st2.peak_db);
                        pcm16(&x)
                    }
                    #[cfg(not(feature = "onnx"))]
                    {
                        // Backend Python sudah menulis wav 24 kHz 16-bit.
                        match std::fs::read(&tmp) {
                            Ok(b) if b.len() > 44 => b[44..].to_vec(),
                            Ok(b) => b,
                            Err(e) => {
                                let _ = tx.blocking_send(Err(std::io::Error::other(format!(
                                    "baca potongan: {e}"
                                ))));
                                return;
                            }
                        }
                    }
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    let _ = tx.blocking_send(Err(std::io::Error::other(e)));
                    return;
                }
            };
            let _ = std::fs::remove_file(&tmp);
            if i > 0 {
                let jeda = vec![0u8; sampel_jeda(&teks[i - 1], st2.tempo) * 2];
                if !kirim(&tx, jeda) {
                    return;
                }
            }
            if !kirim(&tx, bytes) {
                return; // klien pergi
            }
            eprintln!("[stream] potongan {}/{} terkirim", i + 1, n_chunks);
        }
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, tipe)
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-cache", "miss")
        .header("x-stream", "1")
        .header("x-chunks", n.to_string())
        .header("x-takes", takes.to_string())
        .body(axum::body::Body::from_stream(ReceiverStream::new(rx)))
        .unwrap()
}

#[tokio::main]
async fn main() {
    let lang_code = env_or("LARAS_LANG", "id");
    let Some(bahasa) = lang::get(&lang_code) else {
        eprintln!(
            "bahasa \"{lang_code}\" belum didukung. Tersedia: {}",
            lang::codes().join(", ")
        );
        std::process::exit(2);
    };

    // Penjaga divalidasi sebelum model dimuat atau worker dijalankan:
    // bind terbuka tanpa token gagal tertutup di sini, bukan sesudah
    // kerja mahal selesai.
    let bind = env_or("BIND", "127.0.0.1");
    let penjaga = match Penjaga::dari_env(&bind) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    let port: u16 = env_or("PORT", "8080").parse().unwrap_or(8080);
    let cache_dir = PathBuf::from(env_or("CACHE_DIR", "data/cache"));
    std::fs::create_dir_all(&cache_dir).expect("cache dir");
    let ref_wav = env_or("REF_WAV", "data/ref/suara.wav");
    let takes: u32 = env_or("TAKES", "3").parse().unwrap_or(3);
    let chunk = env_or("CHUNK", "1") != "0";
    let chunk_takes: u32 = env_or("CHUNK_TAKES", "1").parse().unwrap_or(1);
    let chunk_retry: u32 = env_or("CHUNK_RETRY", "3").parse().unwrap_or(3);
    // nan/inf ditolak: perbandingan WER dengan nan selalu False, berhenti
    // awal mati diam-diam. Nilai rusak jatuh ke bawaan yang sama dengan
    // backend native dan worker.py.
    let asr_accept: f32 = env_or("ASR_ACCEPT", "0.15")
        .parse()
        .ok()
        .filter(|v: &f32| v.is_finite())
        .unwrap_or(0.15);
    let chunk_min_words: usize = env_or("CHUNK_MIN_WORDS", "20").parse().unwrap_or(20);
    let loudness: f32 = env_or("LOUDNESS", "-18").parse().unwrap_or(-16.0);
    let peak_db: f32 = env_or("PEAK_DB", "-1.5").parse().unwrap_or(-1.5);
    // 0 = pakai semua inti yang tersedia.
    let threads: usize = env_or("THREADS", "0").parse::<usize>().unwrap_or(0);

    // Normalisasi sekali: spasi dan huruf besar tidak boleh diam-diam
    // jatuh ke bawaan, dan kunci cache ikut nilai ternormalisasi.
    let gaya = std::env::var("GAYA")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let temperature = temperature_efektif(&gaya, std::env::var("TEMP").ok().as_deref());
    let tempo = tempo_efektif(&gaya, std::env::var("TEMPO").ok().as_deref());

    #[cfg(feature = "onnx")]
    let backend = {
        use laras::onnx::Params;
        let models = PathBuf::from(env_or("MODELS_DIR", "data/models"));
        let mut params = Params {
            temperature,
            ..Params::default()
        };
        if let Ok(v) = std::env::var("EOS") {
            if let Ok(v) = v.parse() {
                params.eos_threshold = v;
            }
        }
        if let Ok(v) = std::env::var("FLOW_STEPS") {
            if let Ok(v) = v.parse() {
                params.flow_steps = v;
            }
        }
        if let Ok(v) = std::env::var("SEED") {
            if let Ok(v) = v.parse() {
                params.seed = v;
            }
        }
        let threads = if threads == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        } else {
            threads
        };
        eprintln!(
            "memuat model native dari {} ({} thread, temp {})",
            models.display(),
            threads,
            params.temperature
        );

        // Pemilih take berbasis ASR: aktif hanya kalau ASR_MODEL diisi.
        #[cfg(feature = "asr")]
        let asr = match std::env::var("ASR_MODEL") {
            Ok(p) if !p.is_empty() => {
                let path = PathBuf::from(&p);
                eprintln!("memuat model ASR dari {}", path.display());
                let a = asr::Asr::new(&path, threads).expect("gagal memuat model ASR");
                Some(a)
            }
            _ => None,
        };

        Backend::Native(
            native::Native::new(
                models,
                threads,
                params,
                &lang_code,
                #[cfg(feature = "asr")]
                asr,
            )
            .expect("gagal memuat model ONNX"),
        )
    };

    #[cfg(not(feature = "onnx"))]
    let backend = {
        let _ = threads;
        let python = env_or("WORKER_PY", "python3");
        let script = env_or("WORKER_SCRIPT", "worker.py");
        eprintln!("menjalankan worker: {python} {script}");
        Backend::Worker(worker::Worker::spawn(
            &python,
            &script,
            &[
                ("WORKER_OUT", env_or("WORKER_OUT", "data/out")),
                ("USE_ASR", env_or("USE_ASR", "1")),
                ("EOS", env_or("EOS", "-3.0")),
                ("HF_HOME", env_or("HF_HOME", "data/hf")),
            ],
        ))
    };

    let asr_aktif = backend.asr_aktif();
    let state = Arc::new(AppState {
        backend: Mutex::new(backend),
        cache_dir,
        chunk,
        chunk_takes,
        chunk_retry,
        asr_aktif,
        asr_accept,
        chunk_min_words,
        loudness,
        peak_db,
        gaya,
        temperature,
        tempo,
        voice_dir: match std::env::var("VOICE_DIR") {
            Ok(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
            // Bawaan: direktori REF_WAV, tempat operator menaruh suara.
            _ => std::path::Path::new(&ref_wav)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
        },
        ref_wav,
        takes,
        antrean: Arc::new(Semaphore::new(env_angka("MAX_CONCURRENT", 1usize).max(1))),
        tunggu_antrean: Duration::from_secs(env_angka("QUEUE_WAIT", 120u64)),
        lang: bahasa,
    });

    // Cek referensi lebih awal: lebih baik tahu sekarang daripada baru gagal
    // saat permintaan pertama masuk. Tidak fatal, karena tiap permintaan boleh
    // membawa `voice` sendiri.
    if !std::path::Path::new(&state.ref_wav).exists() {
        eprintln!(
            "peringatan: referensi suara {} tidak ada.\n  \
             ambil contoh CC0: scripts/unduh-model.sh\n  \
             atau set REF_WAV ke rekaman sendiri (WAV/MP3, 10–15 detik).",
            state.ref_wav
        );
    }

    let app = bangun_router(state, penjaga.clone());

    let addr = format!("{bind}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("bind");
    eprintln!(
        "laras {} (bahasa {}) listening on http://{addr} (token: {})",
        env!("CARGO_PKG_VERSION"),
        bahasa.code(),
        if penjaga.token.is_some() {
            "wajib"
        } else {
            "tidak dipakai"
        }
    );
    // `ConnectInfo` dipakai pembatas laju untuk tahu klien mana yang memanggil.
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_stream_44_byte_dan_sah() {
        let h = wav_header_stream();
        assert_eq!(h.len(), 44);
        assert_eq!(&h[..4], b"RIFF");
        assert_eq!(&h[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([h[20], h[21]]), 1, "PCM");
        assert_eq!(u16::from_le_bytes([h[22], h[23]]), 1, "mono");
        assert_eq!(u32::from_le_bytes([h[24], h[25], h[26], h[27]]), 24_000);
        assert_eq!(u16::from_le_bytes([h[34], h[35]]), 16, "16-bit");
        assert_eq!(&h[36..40], b"data");
        assert_eq!(u32::from_le_bytes([h[40], h[41], h[42], h[43]]), u32::MAX);
    }

    #[test]
    fn pcm16_dua_byte_per_sampel_dan_dibatasi() {
        assert_eq!(pcm16(&[0.0, 1.0, -1.0, 2.0, -2.0]).len(), 10);
        let b = pcm16(&[1.0]);
        assert_eq!(i16::from_le_bytes([b[0], b[1]]), 32767);
        let b = pcm16(&[-2.0]);
        assert_eq!(i16::from_le_bytes([b[0], b[1]]), -32767);
    }

    #[test]
    fn takes_potongan_naik_hanya_dengan_asr() {
        // Teks utuh: jatah yang diminta.
        assert_eq!(hitung_takes(1, 3, 1, 3, true), 3);
        // Dipecah + ASR: jatah retry, backend berhenti awal kalau bagus.
        assert_eq!(hitung_takes(4, 3, 1, 3, true), 3);
        // Dipecah tanpa ASR: tetap CHUNK_TAKES, tidak ada yang menilai.
        assert_eq!(hitung_takes(4, 3, 1, 3, false), 1);
        // CHUNK_TAKES lebih besar dari retry tidak diturunkan.
        assert_eq!(hitung_takes(4, 3, 5, 3, true), 5);
        // Retry dimatikan lewat CHUNK_RETRY=1.
        assert_eq!(hitung_takes(4, 3, 1, 1, true), 1);
    }

    #[test]
    fn kunci_cache_ikut_konfigurasi_asr() {
        let tanpa = kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "", 0.35, 1.0);
        // Tanpa ASR ambang tidak berpengaruh: kunci sama.
        assert_eq!(
            tanpa,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.3, "", 0.35, 1.0)
        );
        // ASR aktif beda dari tanpa ASR, dan beda ambang beda kunci.
        assert_ne!(
            tanpa,
            kunci_cache("halo", "ref.wav", 3, false, true, 0.15, "", 0.35, 1.0)
        );
        assert_ne!(
            kunci_cache("halo", "ref.wav", 3, false, true, 0.15, "", 0.35, 1.0),
            kunci_cache("halo", "ref.wav", 3, false, true, 0.3, "", 0.35, 1.0)
        );
    }

    #[test]
    fn kunci_cache_beda_mode_walau_takes_sama() {
        // Jatah take teks utuh (TAKES) dan potongan dengan ASR
        // (CHUNK_RETRY) bawaannya sama-sama 3: mode yang membedakan
        // audionya, jadi mode yang harus membedakan kuncinya.
        assert_ne!(
            kunci_cache("halo dunia", "ref.wav", 3, false, true, 0.15, "", 0.35, 1.0),
            kunci_cache("halo dunia", "ref.wav", 3, true, true, 0.15, "", 0.35, 1.0)
        );
        // Tanpa ASR pun jalur utuh dan jalur pecah beda hasil.
        assert_ne!(
            kunci_cache(
                "halo dunia",
                "ref.wav",
                1,
                false,
                false,
                0.15,
                "",
                0.35,
                1.0
            ),
            kunci_cache("halo dunia", "ref.wav", 1, true, false, 0.15, "", 0.35, 1.0)
        );
        // Mode yang sama tetap kunci yang sama: /tts dan /tts/stream
        // harus bertemu di cache yang sama untuk jalur yang sama.
        assert_eq!(
            kunci_cache("halo dunia", "ref.wav", 3, true, true, 0.15, "", 0.35, 1.0),
            kunci_cache("halo dunia", "ref.wav", 3, true, true, 0.15, "", 0.35, 1.0)
        );
    }

    #[test]
    fn preset_gaya_semua_dan_tak_dikenal() {
        assert_eq!(preset_gaya("energik"), Some((0.40, 0.95)));
        assert_eq!(preset_gaya("senang"), Some((0.40, 0.95)));
        assert_eq!(preset_gaya("marah"), Some((0.40, 1.0)));
        assert_eq!(preset_gaya("sedih"), Some((0.30, 0.90)));
        assert_eq!(preset_gaya(""), None);
        assert_eq!(preset_gaya("netral"), None);
        // Tanpa gaya dan tanpa override: bawaan Params dan tempo 1,0.
        assert_eq!(temperature_efektif("", None), 0.35);
        assert_eq!(tempo_efektif("", None), 1.0);
        assert_eq!(temperature_efektif("takdikenal", None), 0.35);
        assert_eq!(tempo_efektif("takdikenal", None), 1.0);
    }

    #[test]
    fn temp_dan_tempo_menimpa_preset() {
        assert_eq!(temperature_efektif("sedih", None), 0.30);
        assert_eq!(temperature_efektif("sedih", Some("0.5")), 0.5);
        assert_eq!(temperature_efektif("senang", Some("bukan-angka")), 0.40);
        assert_eq!(temperature_efektif("senang", Some("nan")), 0.40);
        assert_eq!(tempo_efektif("sedih", None), 0.90);
        assert_eq!(tempo_efektif("sedih", Some("1.25")), 1.25);
        assert_eq!(tempo_efektif("marah", Some("0.5")), 0.5);
        assert_eq!(tempo_efektif("marah", Some("2.0")), 2.0);
    }

    #[test]
    fn tempo_rusak_jatuh_ke_bawaan_gaya() {
        for rusak in ["0.49", "2.01", "0", "-1", "nan", "inf", "-inf", "abc", ""] {
            assert_eq!(
                tempo_efektif("senang", Some(rusak)),
                0.95,
                "TEMPO={rusak} harus jatuh ke bawaan senang"
            );
            assert_eq!(tempo_efektif("", Some(rusak)), 1.0);
        }
    }

    #[test]
    fn kunci_cache_beda_gaya_temp_tempo() {
        let dasar = kunci_cache(
            "halo", "ref.wav", 3, false, false, 0.15, "senang", 0.40, 0.95,
        );
        // Sama persis: kunci sama, /tts dan /tts/stream bertemu.
        assert_eq!(
            dasar,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "senang", 0.40, 0.95)
        );
        // energik angkanya sama dengan senang, gayanya beda: kunci beda.
        assert_ne!(
            dasar,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "energik", 0.40, 0.95)
        );
        assert_ne!(
            dasar,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "sedih", 0.30, 0.90)
        );
        // TEMP menimpa: temperature efektif beda, kunci beda.
        assert_ne!(
            dasar,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "senang", 0.50, 0.95)
        );
        // TEMPO menimpa: tempo efektif beda, kunci beda.
        assert_ne!(
            dasar,
            kunci_cache("halo", "ref.wav", 3, false, false, 0.15, "senang", 0.40, 1.25)
        );
    }

    #[test]
    fn rapikan_sampel_tempo_satu_potongan() {
        let s = vec![0.1f32; 100];
        // Tempo 1,0 dan loudness mati: apa adanya.
        assert_eq!(rapikan_sampel(&s, 1.0, 0.0, -1.5), s);
        // Satu kalimat pun kena tempo: sedih 0,90 memanjangkan,
        // TEMPO 2,0 memendekkan jadi separuh.
        assert_eq!(rapikan_sampel(&s, 0.90, 0.0, -1.5).len(), 111);
        assert_eq!(rapikan_sampel(&s, 0.95, 0.0, -1.5).len(), 105);
        assert_eq!(rapikan_sampel(&s, 2.0, 0.0, -1.5).len(), 50);
        assert!(rapikan_sampel(&[], 0.90, 0.0, -1.5).is_empty());
    }

    #[test]
    fn jeda_stream_ikut_tempo() {
        let dasar = sampel_jeda("Halo.", 1.0);
        assert!(dasar > 0);
        assert_eq!(sampel_jeda("Halo.", 0.5), dasar * 2);
        assert!(sampel_jeda("Halo.", 0.90) > dasar);
        assert!(sampel_jeda("Halo.", 2.0) < dasar);
    }

    #[test]
    fn cache_key_stabil_dan_pendek() {
        let a = hash_key("halo|ref.wav|3");
        assert_eq!(a, hash_key("halo|ref.wav|3"));
        assert_ne!(a, hash_key("halo|ref.wav|1"));
        assert_eq!(a.len(), 24);
    }

    // ------------------------------------------------------------ tes HTTP
    //
    // Rute diuji lewat `Service::oneshot`: tidak ada port yang dibuka, tapi
    // permintaannya melewati axum sungguhan — layer, ekstraktor, dan handler
    // yang sama dengan produksi.

    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn state_uji() -> Arc<AppState> {
        Arc::new(AppState {
            backend: Mutex::new(Backend::Uji),
            cache_dir: PathBuf::from("/srv/rahasia/cache"),
            ref_wav: "/srv/rahasia/suara.wav".to_string(),
            voice_dir: std::env::temp_dir().join("laras-uji-voice"),
            takes: 1,
            chunk: false,
            chunk_takes: 1,
            chunk_retry: 3,
            asr_aktif: false,
            asr_accept: 0.15,
            chunk_min_words: 20,
            loudness: 0.0,
            peak_db: -1.5,
            gaya: String::new(),
            temperature: 0.35,
            tempo: 1.0,
            antrean: Arc::new(Semaphore::new(1)),
            tunggu_antrean: Duration::from_millis(30),
            lang: lang::get("id").expect("profil bahasa id"),
        })
    }

    fn penjaga_uji(token: Option<&str>, laju: Option<u32>, waktu_ms: u64) -> Penjaga {
        Penjaga {
            token: token.map(str::to_string),
            laju: laju.map(|n| Arc::new(Laju::baru(n))),
            batas_waktu: Duration::from_millis(waktu_ms),
            batas_body: 1024,
        }
    }

    async fn minta(app: Router, req: Request) -> (StatusCode, axum::http::HeaderMap, String) {
        let res = app.oneshot(req).await.expect("layer");
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    fn req_json(uri: &str, body: &str, token: Option<&str>) -> Request {
        let mut b = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(t) = token {
            b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        b.body(axum::body::Body::from(body.to_string()))
            .expect("request")
    }

    fn req_get(uri: &str, xff: Option<&str>) -> Request {
        let mut b = Request::builder().uri(uri);
        if let Some(ip) = xff {
            // XFF hanya dipercaya dari proxy loopback: tes laju memakai
            // peer loopback seperti nginx di mesin yang sama.
            b = b
                .header("x-forwarded-for", ip)
                .extension(ConnectInfo("127.0.0.1:1234".parse::<SocketAddr>().unwrap()));
        }
        b.body(axum::body::Body::empty()).expect("request")
    }

    #[tokio::test]
    async fn health_tetap_jalan_tanpa_token() {
        let app = bangun_router(state_uji(), penjaga_uji(Some("rahasia"), None, 5_000));
        let (status, _, body) = minta(app, req_get("/health", None)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"ok\":true"), "{body}");
        assert!(body.contains("\"kind\":\"uji\""), "{body}");
        // Health bebas token: path filesystem tidak boleh bocor.
        assert!(!body.contains("rahasia"), "{body}");
        assert!(!body.contains("default_voice"), "{body}");
        assert!(!body.contains("cache_dir"), "{body}");
    }

    #[tokio::test]
    async fn halaman_depan_terbuka_tanpa_token() {
        let app = bangun_router(state_uji(), penjaga_uji(Some("rahasia"), Some(1), 5_000));
        let (status, headers, body) = minta(app.clone(), req_get("/", None)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .map(|v| v.to_str().unwrap()),
            Some("text/html; charset=utf-8")
        );
        assert!(body.contains("Laras"), "halaman harus punya judul");
        assert!(body.contains("/tts"), "halaman harus menyebut endpoint-nya");

        // Halaman depan juga tidak menghabiskan jatah laju: dengan jatah
        // 1/menit, permintaan berikutnya masih boleh lewat.
        let app = bangun_router(state_uji(), penjaga_uji(None, Some(1), 5_000));
        assert_eq!(
            minta(app.clone(), req_get("/", None)).await.0,
            StatusCode::OK
        );
        assert_eq!(
            minta(app, req_get("/normalize?text=a", None)).await.0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn tts_tanpa_token_ditolak_401() {
        let app = bangun_router(state_uji(), penjaga_uji(Some("rahasia"), None, 5_000));
        let (status, headers, _) = minta(app, req_json("/tts", r#"{"text":"halo"}"#, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            headers
                .get(header::WWW_AUTHENTICATE)
                .map(|v| v.to_str().unwrap()),
            Some("Bearer")
        );
    }

    #[tokio::test]
    async fn token_salah_ditolak_token_benar_diteruskan() {
        let app = bangun_router(state_uji(), penjaga_uji(Some("rahasia"), None, 5_000));
        let (status, _, _) = minta(
            app.clone(),
            req_json("/tts", r#"{"text":"halo"}"#, Some("salah")),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // Lolos penjaga, lalu gagal di backend uji — yang penting bukan 401.
        let (status, _, body) =
            minta(app, req_json("/tts", r#"{"text":"halo"}"#, Some("rahasia"))).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
        assert!(body.contains("backend uji"), "{body}");
    }

    #[tokio::test]
    async fn teks_kosong_ditolak_400() {
        let app = bangun_router(state_uji(), penjaga_uji(None, None, 5_000));
        let (status, _, body) = minta(app, req_json("/tts", r#"{"text":"   "}"#, None)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("kosong"), "{body}");
    }

    #[tokio::test]
    async fn body_json_rusak_ditolak_klien() {
        let app = bangun_router(state_uji(), penjaga_uji(None, None, 5_000));
        let (status, _, _) = minta(app, req_json("/tts", r#"{"text":"#, None)).await;
        assert!(status.is_client_error(), "{status}");
    }

    #[tokio::test]
    async fn normalize_lewat_rute_asli() {
        let app = bangun_router(state_uji(), penjaga_uji(None, None, 5_000));
        let (status, _, body) = minta(app, req_get("/normalize?text=Halo%2C%20dunia", None)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("\"normalized\""), "{body}");
        assert!(body.contains("\"lang\":\"id\""), "{body}");
    }

    #[tokio::test]
    async fn laju_dibatasi_per_klien_dan_ada_retry_after() {
        let app = bangun_router(state_uji(), penjaga_uji(None, Some(1), 5_000));
        assert_eq!(
            minta(app.clone(), req_get("/normalize?text=a", Some("10.0.0.1")))
                .await
                .0,
            StatusCode::OK
        );
        let (status, headers, _) =
            minta(app.clone(), req_get("/normalize?text=b", Some("10.0.0.1"))).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(
            headers.get(header::RETRY_AFTER).is_some(),
            "butuh Retry-After"
        );
        // Klien lain punya jatahnya sendiri.
        assert_eq!(
            minta(app, req_get("/normalize?text=c", Some("10.0.0.2")))
                .await
                .0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn body_melebihi_batas_ditolak_413() {
        let app = bangun_router(state_uji(), penjaga_uji(None, None, 5_000));
        let besar = format!(r#"{{"text":"{}"}}"#, "a".repeat(2_000));
        let (status, _, _) = minta(app, req_json("/tts", &besar, None)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn batas_waktu_memotong_permintaan_lambat() {
        let app = Router::new()
            .route(
                "/lambat",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    "selesai"
                }),
            )
            .layer(middleware::from_fn_with_state(
                penjaga_uji(None, None, 50),
                batas_waktu,
            ));
        let (status, _, _) = minta(app, req_get("/lambat", None)).await;
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    }

    #[tokio::test]
    async fn antrean_penuh_dijawab_429_lalu_pulih() {
        let antrean = Arc::new(Semaphore::new(1));
        let pegang = ambil_izin(&antrean, Duration::from_millis(5))
            .await
            .expect("slot pertama harus dapat");
        let tolak = ambil_izin(&antrean, Duration::from_millis(20)).await;
        let tolak = tolak.expect_err("slot kedua harus ditolak");
        assert_eq!(tolak.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(tolak.retry_after, Some(5));
        assert_eq!(
            tolak.jadi_response().headers().get(header::RETRY_AFTER),
            Some(&"5".parse().unwrap())
        );
        drop(pegang);
        assert!(ambil_izin(&antrean, Duration::from_millis(20))
            .await
            .is_ok());
    }

    #[test]
    fn atur_tempo_memanjangkan_dan_memendekkan() {
        let s = vec![0.0f32; 100];
        assert_eq!(atur_tempo(&s, 1.0).len(), 100);
        assert_eq!(atur_tempo(&s, 0.95).len(), 105);
        assert_eq!(atur_tempo(&s, 2.0).len(), 50);
        assert!(atur_tempo(&[], 0.95).is_empty());
    }

    #[test]
    fn token_dibandingkan_tanpa_bocor_panjang() {
        assert!(sama_konstan("rahasia", "rahasia"));
        assert!(!sama_konstan("rahasia", "rahasib"));
        assert!(!sama_konstan("rahasia", "rahasiaa"));
        assert!(!sama_konstan("", "rahasia"));
    }

    #[test]
    fn bind_publik_tanpa_token_gagal_tertutup() {
        let buat = |bind: &str, token: Option<&str>, rate: Option<u32>| {
            Penjaga::dari_nilai(
                bind,
                token.map(str::to_string),
                rate,
                Duration::from_secs(5),
                1024,
            )
        };
        // Terbuka ke jaringan tanpa token: menolak, bukan memperingatkan.
        assert!(buat("0.0.0.0", None, None).is_err());
        assert!(buat("192.168.1.10", None, Some(10)).is_err());
        assert!(buat("nama-host-asing", None, None).is_err());
        // Dengan token boleh, dan batas laju wajib menyala walau
        // RATE_LIMIT kosong atau sengaja 0.
        let p = buat("0.0.0.0", Some("rahasia"), None).expect("token ada");
        assert_eq!(p.laju.expect("laju wajib").batas, LAJU_BAWAAN_PUBLIK);
        let p = buat("0.0.0.0", Some("rahasia"), Some(0)).expect("token ada");
        assert_eq!(p.laju.expect("laju wajib").batas, LAJU_BAWAAN_PUBLIK);
        let p = buat("0.0.0.0", Some("rahasia"), Some(7)).expect("token ada");
        assert_eq!(p.laju.expect("laju dari env").batas, 7);
        // Loopback tetap jalan untuk dev lokal tanpa token dan tanpa laju.
        for bind in ["127.0.0.1", "127.0.0.2", "::1", "localhost"] {
            let p = buat(bind, None, None).expect("loopback boleh");
            assert!(p.token.is_none() && p.laju.is_none(), "{bind}");
        }
    }

    #[test]
    fn kunci_klien_xff_tidak_bisa_dipalsukan_langsung() {
        let buat = |peer: &str, xff: Option<&str>| {
            let mut b = Request::builder().uri("/normalize");
            if let Some(x) = xff {
                b = b.header("x-forwarded-for", x);
            }
            b.extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()))
                .body(axum::body::Body::empty())
                .unwrap()
        };
        // Koneksi langsung: XFF titipan diabaikan, kunci alamat socket.
        assert_eq!(
            kunci_klien(&buat("203.0.113.9:5555", Some("10.0.0.1"))),
            "203.0.113.9"
        );
        // Di belakang proxy loopback: entri terakhir yang dipakai, entri
        // titipan penyerang di depan tidak mengganti kunci.
        assert_eq!(
            kunci_klien(&buat("127.0.0.1:5555", Some("10.0.0.1, 198.51.100.7"))),
            "198.51.100.7"
        );
        assert_eq!(kunci_klien(&buat("127.0.0.1:5555", None)), "127.0.0.1");
    }

    fn dir_voice_uji(nama: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("laras-voice-{nama}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir voice uji");
        dir
    }

    #[test]
    fn voice_hanya_nama_di_direktori_voice() {
        let dir = dir_voice_uji("allowlist");
        std::fs::write(dir.join("suara.wav"), b"wav").unwrap();
        std::fs::write(dir.join("lain.mp3"), b"mp3").unwrap();
        std::fs::write(dir.join("suara saya é.wav"), b"wav").unwrap();
        // Nama polos dan nama berekstensi sama-sama sah.
        assert!(selesaikan_voice(&dir, "suara")
            .unwrap()
            .ends_with("suara.wav"));
        assert!(selesaikan_voice(&dir, "suara.wav").is_ok());
        // Spasi dan unicode sah, sama seperti nama berkas di disk.
        assert!(selesaikan_voice(&dir, "suara saya é")
            .unwrap()
            .ends_with("suara saya é.wav"));
        assert!(selesaikan_voice(&dir, "suara saya é.wav").is_ok());
        assert!(selesaikan_voice(&dir, "lain")
            .unwrap()
            .ends_with("lain.mp3"));
        // Path bebas, traversal, dan ekstensi asing ditolak dengan
        // jawaban yang sama seperti nama yang tidak ada.
        for jahat in [
            "../suara",
            "..\\suara",
            "/etc/passwd",
            "sub/suara.wav",
            "suara.txt",
            ".suara",
            "",
            "tidak-ada",
            "suara..wav",
        ] {
            assert_eq!(
                selesaikan_voice(&dir, jahat).unwrap_err(),
                "voice tidak dikenal",
                "{jahat}"
            );
        }
        // Symlink di dalam direktori yang menunjuk keluar ikut ditolak.
        #[cfg(unix)]
        {
            let luar = dir_voice_uji("luar");
            std::fs::write(luar.join("privat.wav"), b"wav").unwrap();
            std::os::unix::fs::symlink(luar.join("privat.wav"), dir.join("tautan.wav")).unwrap();
            assert!(selesaikan_voice(&dir, "tautan").is_err());
            let _ = std::fs::remove_dir_all(&luar);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn voice_path_bebas_ditolak_400_di_kedua_rute() {
        let app = bangun_router(state_uji(), penjaga_uji(None, None, 5_000));
        for uri in ["/tts", "/tts/stream"] {
            let (status, _, body) = minta(
                app.clone(),
                req_json(uri, r#"{"text":"halo","voice":"../../etc/passwd"}"#, None),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} {body}");
            assert!(body.contains("voice tidak dikenal"), "{uri} {body}");
        }
        // Nama sah di direktori voice lolos allowlist, lalu gagal di
        // backend uji seperti permintaan biasa.
        let dir = std::env::temp_dir().join("laras-uji-voice");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("suara.wav"), b"wav").unwrap();
        let (status, _, body) = minta(
            app,
            req_json("/tts", r#"{"text":"halo","voice":"suara"}"#, None),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
        assert!(body.contains("backend uji"), "{body}");
    }
}
