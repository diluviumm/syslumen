# Syslumen

[![release](https://img.shields.io/github/v/release/diluviumm/syslumen?label=release)](https://github.com/diluviumm/syslumen/releases)
[![CI](https://github.com/diluviumm/syslumen/actions/workflows/ci.yml/badge.svg)](https://github.com/diluviumm/syslumen/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![rust](https://img.shields.io/badge/rust-1.100%2B-orange)](Cargo.toml)

**Penjelajah desktop native untuk jejak syscall Linux.** Arahkan ke log
`strace` (atau output `perf script`, `ftrace`, `perf trace`) dan baca sebagai
tabel yang bisa difilter, timeline per thread, dan ringkasan berbahasa awam —
bukan dinding teks.

`strace` adalah alat pertama yang dipakai developer Linux saat program
bermasalah, tapi outputnya teks mentah: menjawab *"kenapa startup 3 detik?"*,
*"file mana yang dibuka berulang?"* atau *"syscall mana yang terus gagal?"*
berarti grep dan kehilangan konteks. Viewer yang ada berupa TUI terminal,
halaman browser tempat trace ditempel, atau analyzer berat. Syslumen adalah
penjelajah desktop native, dibangun dengan Rust dan GPUI.

> Versi Inggris (sumber utama): [README.md](README.md). Antarmuka aplikasi
> berbahasa Inggris.

```
┌ Syslumen ─ trace.log ─────────────────────────────────────────────────────┐
│ 1.2M events | 1.1M syscalls | 48k errors | 0 unparsed | 3.4k paired       │
├───────────────────────────────────────────────────────────────────────────┤
│ [filter: openat          ] [errors only] [>= 100 us]   312 / 1.2M events  │
├───────────────────────────────────────────────────────────────────────────┤
│ [Events] [Timeline] [Summary] [Diff] [Flame]                               │
│ time       pid    syscall     args                    result    duration    │
│ 16:50:27   209723 openat      AT_FDCWD, "/etc/ld.so…  3         4 us        │
│ 16:50:27   209726 rt_sigproc  SIG_SETMASK, [INT…      0         4 us        │
└───────────────────────────────────────────────────────────────────────────┘
```

## Pasang

Binary siap pakai (Linux x86-64) terlampir di setiap
[release](https://github.com/diluviumm/syslumen/releases): tarball portabel dan
AppImage, plus file `SHA256SUMS` untuk verifikasi.

Dari sumber — butuh Rust 1.100 atau lebih baru, desktop Linux dengan Wayland
atau X11 dan dukungan Vulkan:

```sh
git clone https://github.com/diluviumm/syslumen
cd syslumen
cargo install --path .        # atau: cargo build --release
./packaging/install.sh        # desktop entry dan ikon untuk user saat ini
```

Paket crates.io masih berisi seri pengembangan pra-publik (0.5.22 ke bawah);
lini rilis publik ada di repositori ini.

## Mulai cepat

Ambil trace dan buka:

```sh
strace -f -tt -T -y -o trace.log ./your-program
syslumen trace.log
```

Tombol yang benar-benar dipakai:

| Tombol | Fungsi |
|---|---|
| `j` / `k` (atau panah) | bergerak antar event |
| `/` | filter — `openat`, `errno:ENOENT`, `path:/etc`, `pid:1234`, … |
| `e` | errors only |
| `[` / `]` | lompat antar event dari satu file descriptor |
| `1`–`5` | tab: events, timeline, summary, diff, flame |
| `m` | man page syscall terpilih |
| `b` / `n` | bookmark / catatan event terpilih |
| `?` | panel bantuan dalam aplikasi |

Belum ada trace? Layar sambutan membuka trace demo bawaan.

## Kemampuannya

### Membaca trace

- Output `strace -f -tt -ttt -r -T -y -yy -k`, termasuk pasangan
  `<unfinished ...>` / `<... resumed>` dan anotasi fd dari `-y`. Timestamp
  wajib ada: tanpa `-tt`/`-ttt`/`-r` baris tidak bisa ditempatkan dalam waktu.
- Output `perf script`, `ftrace` dan `perf trace`, dideteksi otomatis (pasangan
  enter/exit dipasangkan per pid; baris `perf trace` sudah membawa durasi dan
  nilai return).
- Satu file, beberapa file digabung urut waktu (argumen CLI, multi-select di
  dialog buka, atau di-drop bersama), stdin lewat `-`, atau drag and drop ke
  jendela.
- Perintah yang dijalankan di bawah strace dari UI, atau `--run` di CLI.
- `--follow` memuat ulang tampilan saat file tumbuh. Trace besar dibuka di
  balik progress bar dengan tombol cancel, dan estimasi memperingatkan sebelum
  trace yang tidak muat di memori dibuka.
- Parser toleran: baris tak dikenal dihitung, bukan fatal, dan Summary
  menampilkannya beserta alasan gagalnya.

### Menjelajah

- Tabel event virtualized — waktu, pid, syscall, args, hasil, durasi — yang
  hanya merender baris terlihat, jadi trace jutaan baris tetap mulus.
- Klik header kolom untuk sortir, klik lagi untuk membalik, ketiga kali untuk
  menghapus; seret tepi header untuk mengubah lebar kolom.
- `w` membuka jendela lain dengan trace, filter dan pilihan sendiri.

### Mencari dan memfilter

- Teks bebas mencocokkan nama syscall, argumennya (termasuk path) atau thread
  id.
- Filter field: `pid:`, `syscall:`, `path:`, `errno:`, `cat:` (io, file,
  memory, process, sync, network), `time:` (waktu jam di tabel), `fd:`, dan
  `re:` untuk regex.
- Awalan `-` mengecualikan (`-read`). Awalan `?` mencari tanpa menyempitkan
  tabel: yang cocok di-highlight dan `n` / `N` loncat antar match.
- Chip errors only dan durasi minimum; filter bookmarks-only dan notes-only;
  saved filter yang bisa dipakai ulang; riwayat filter di alt+← / alt+→.
- Command palette di `ctrl+k`.

### Memahami trace

- Panel detail per event: args terurai, nilai kembali, flags, hex dump argumen
  buffer, baris trace mentah, dan stack `-k` yang diresolusi ke baris sumber
  bila modulnya masih punya debug info.
- Timeline per thread dengan zoom dan pan, diwarnai per kategori syscall dan
  dilabeli nama thread sendiri (`prctl(PR_SET_NAME)`) bila ada.
- Flame graph dari stack `strace -k`, dibobot durasi syscall.
- Summary: syscall diurutkan per jumlah, total waktu dan error, plus temuan
  berbahasa awam — porsi menunggu, kontensi futex per alamat, probing ENOENT,
  loop EAGAIN, jeda hening, kredensial di argumen, churn mmap, panggilan clock
  yang melewati vDSO. Juga process tree (dari return clone/fork), file
  descriptor terbuka hasil replay anotasi `-y` (kebocoran, file yang dibuka
  berulang, byte baca/tulis per file), peer network dan nama query DNS, baris
  gagal parse, dan tabel `-c` milik strace yang dibandingkan dengan hitungan.
- Man page syscall terpilih di `m` (section 2, lalu 3).

### Membandingkan

- Tab Diff membandingkan trace terbuka dengan trace kedua: per syscall, dan
  sebagai sequence diff (LCS) yang disejajarkan dengan blok perubahan ditandai.
  `--compare other.log` memuatnya dari CLI.

### Membagikan

- Ekspor event terfilter sebagai CSV, JSON, Markdown, laporan HTML mandiri
  (dengan filter di halaman), atau Chrome trace-event JSON untuk
  chrome://tracing dan Perfetto.
- `--summary` headless (dan `--summary --json`) mencetak gambaran yang sama di
  terminal, untuk skrip dan CI.

### Kenyamanan

- Bookmark dan catatan per event, disimpan per trace.
- Settings dengan kotak pencarian: tema dan warna, kepadatan baris, ukuran
  teks, delay tooltip, shortcut keyboard, lebar kolom, ukuran jendela, recent
  files. Semuanya tersimpan di `~/.config/syslumen/config.json` — lihat
  [docs/configuration.md](docs/configuration.md).
- Tooltip di setiap kontrol dan panel bantuan yang ditulis untuk pemula.

## Keyboard

Tombol gerak dan tampilan tetap; aksi global bisa di-rebind di
*Settings → Keyboard shortcuts*.

| Tombol tetap | Fungsi |
|---|---|
| `j` / `k`, ↑ / ↓ | bergerak antar event |
| `g` / `G` | baris pertama / terakhir |
| PageUp / PageDown | loncat 20 baris |
| `[` / `]` | lompat antar event dari satu file descriptor |
| `n` / `N` | match berikut / sebelumnya saat pencarian `?` aktif |
| `1`–`5` | tab: events, timeline, summary, diff, flame |
| alt+← / alt+→ | riwayat filter |
| ctrl+k | command palette |
| Esc | tutup overlay yang terbuka |

| Tombol aksi bawaan | Fungsi |
|---|---|
| `/` | fokus ke filter |
| `?` | bantuan |
| `m` | man page syscall terpilih |
| `e` | errors only |
| `d` | putar durasi minimum |
| `x` / `i` | bookmarks only / notes only |
| `b` | bookmark event terpilih |
| `n` | fokus ke kolom catatan (bila pencarian `?` tidak aktif) |
| `y` | salin baris terpilih |
| `f` | follow trace |
| `o` / `w` | buka trace / buka jendela baru |
| `s` | settings |

Tombol yang selalu dipakai aplikasi (Esc, Enter, panah, Home/End, `j k g G`,
PageUp/PageDown, `1`–`5`, `[` `]`) tidak bisa dijadikan aksi; sisanya bisa
di-rebind.

## Command line

| Opsi | Fungsi |
|---|---|
| `--tab NAME` | buka di `events`, `timeline`, `summary`, `diff` atau `flame` |
| `--sort COLUMN[:asc\|:desc]` | sortir per `time`, `pid`, `syscall`, `result` atau `duration` |
| `--filter QUERY` | mulai dengan filter (sintaks sama dengan kotak cari) |
| `--errors` | mulai dengan errors only |
| `--min-duration US` | sembunyikan syscall lebih cepat dari `US` mikrodetik |
| `--compare FILE` | buka `FILE` di tab Diff (bisa diulang) |
| `--follow` | muat ulang trace saat file tumbuh |
| `--run COMMAND` | jalankan perintah di bawah strace lalu buka trace-nya |
| `--export FORMAT FILE` | tulis `csv`, `json`, `markdown`, `html` atau `chrome` lalu keluar; `-` mencetak ke stdout |
| `--summary FILE` | cetak ringkasan terminal lalu keluar (tambah `--json` untuk JSON) |
| `-h`, `-V` | bantuan / versi |

```sh
syslumen --tab timeline --sort duration:desc trace.log
syslumen --filter "openat -ENOENT" --min-duration 100 trace.log
syslumen --compare before.log after.log
syslumen --run "ls /etc"
syslumen --export markdown events.md trace.log
```

## Pipe, trace remote dan pemakaian headless

`-` membaca trace dari stdin, jadi sumber apa pun bisa memberi input:

```sh
ssh host cat /var/log/app.log | syslumen -
docker exec app cat /tmp/trace.log | syslumen -
journalctl -o cat ... | syslumen -
curl -s https://example.com/trace.log | syslumen -
```

`--summary` mencetak ringkasan terminal tanpa membuka jendela — berguna di
skrip dan lewat SSH:

```sh
strace -f -tt -T -y -o walk.log sh -c 'cat /etc/hostname > /dev/null'
syslumen --summary walk.log
```

```
lines=283 parsed=283 unparsed=0 events=273 syscalls=270 errors=62
      71       0.231 ms     48 err  newfstatat
      29       0.185 ms      0 err  mmap
      22       0.064 ms      0 err  rt_sigaction
      19       0.080 ms      7 err  openat
      15       0.047 ms      0 err  rt_sigprocmask
```

Set `SYSLUMEN_LOG=1` (atau `info`, `warn`, `error`, `debug`) untuk mencetak
diagnostik ke stderr, atau `SYSLUMEN_LOG_FILE=/path/log.txt` untuk menulisnya
ke file.

## Ekspor

CSV, JSON, Markdown, HTML dan Chrome trace dijelaskan dengan contoh di
[docs/exports.md](docs/exports.md).

## Performa

Diukur di mesin Linux 16-core dengan build release (`--summary`, yang
menjalankan parser dan agregasi penuh):

| Trace | Baris | Waktu parse | Peak RSS |
|---|---|---|---|
| 133 MB | 1,47 jt | 0,6 s | 383 MB |

Memori tumbuh linear (sekitar 2,9× ukuran file), jadi trace 1,5 GB butuh
sekitar 4,4 GB RAM — aplikasi memperingatkan sebelum membukanya.

## Cara kerjanya

Parser menyimpan span byte ke teks trace asli alih-alih menyalin string
argumen, dan memasangkan baris `<unfinished ...>` / `<... resumed>` per thread.
UI menyimpan indeks visible yang sudah dihitung dan hanya merender baris di
layar. `src/model/parser.rs` memuat grammar baris; `src/app/` memuat tampilan.
Lebih lanjut di [docs/architecture.md](docs/architecture.md).

## Screenshot

Tur bercaption 21 detik dari layar utama: [docs/tour.mp4](docs/tour.mp4)
(slideshow dari screenshot asli, bukan rekaman interaksi langsung).

<table>
  <tr>
    <td><img src="docs/welcome.png" alt="Layar sambutan"><br><em>Sambutan: drop file atau buka demo</em></td>
    <td><img src="docs/events.png" alt="Tabel event"><br><em>Tabel event</em></td>
  </tr>
  <tr>
    <td><img src="docs/detail.png" alt="Panel detail"><br><em>Event dengan panel detail</em></td>
    <td><img src="docs/timeline.png" alt="Timeline per thread"><br><em>Timeline per thread</em></td>
  </tr>
  <tr>
    <td><img src="docs/summary.png" alt="Summary"><br><em>Summary dan temuan</em></td>
    <td><img src="docs/flame.png" alt="Flame graph"><br><em>Flame graph dari <code>strace -k</code></em></td>
  </tr>
  <tr>
    <td><img src="docs/diff.png" alt="Diff"><br><em>Diff terhadap trace lain</em></td>
    <td><img src="docs/settings.png" alt="Settings"><br><em>Settings</em></td>
  </tr>
  <tr>
    <td><img src="docs/help.png" alt="Panel bantuan"><br><em>Panel bantuan</em></td>
    <td></td>
  </tr>
</table>

## Dokumentasi

- [docs/faq.md](docs/faq.md) — tabel kosong, argumen terpotong, file raksasa,
  display headless, stack hilang, trace terkompresi.
- [docs/configuration.md](docs/configuration.md) — format file settings.
- [docs/exports.md](docs/exports.md) — setiap format ekspor dengan contoh.
- [docs/architecture.md](docs/architecture.md) — susunan kode.
- [CHANGELOG.md](CHANGELOG.md) — catatan rilis.
- [ROADMAP.md](ROADMAP.md) — rencana berikutnya.

## Berkontribusi

Lihat [CONTRIBUTING.md](CONTRIBUTING.md). Issue dan pull request terbuka.

## Lisensi

MIT.
