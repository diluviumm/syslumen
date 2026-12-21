# Syslumen

[![CI](https://github.com/diluviumm/syslumen-staging/actions/workflows/ci.yml/badge.svg)](https://github.com/diluviumm/syslumen-staging/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/syslumen)](https://crates.io/crates/syslumen)
[![license](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Penjelajah jejak syscall native untuk Linux, dibangun dengan Rust dan GPUI.
Buka log `strace` dan baca sebagai tabel yang bisa difilter, timeline per
thread, dan ringkasan — bukan dinding teks.

> Versi Inggris (sumber utama): [README.md](README.md). Antarmuka aplikasi
> berbahasa Inggris.

```
┌ Syslumen ─ trace.log ─────────────────────────────────────────────────────┐
│ 1.2M events | 1.1M syscalls | 48k errors | 0 unparsed | 3.4k paired       │
├───────────────────────────────────────────────────────────────────────────┤
│ [filter: openat          ] [errors only] [>= 100 us]   312 / 1.2M events  │
├───────────────────────────────────────────────────────────────────────────┤
│ [Events] [Timeline] [Summary]                                              │
│ time       pid    syscall     args                    result    duration    │
│ 16:50:27   209723 openat      AT_FDCWD, "/etc/ld.so…  3         4 us        │
│ 16:50:27   209726 rt_sigproc  SIG_SETMASK, [INT…      0         4 us        │
└───────────────────────────────────────────────────────────────────────────┘
```

## Kenapa

`strace` adalah salah satu alat diagnostik paling berguna di Linux, tapi
outputnya teks mentah. Menjawab pertanyaan seperti "kenapa program ini butuh 3
detik saat start", "file mana yang dibuka berulang-ulang" atau "syscall mana
yang gagal" berarti grep dan kehilangan konteks. Viewer yang ada umumnya TUI
terminal, halaman browser tempat trace ditempel, atau analizer trace yang
berat; Syslumen adalah penjelajah desktop native.

## Fitur

- Mem-parse output `strace -f -tt -T -y`, termasuk pasangan `<unfinished ...>` /
  `<... resumed>` dan anotasi fd dari `-y`.
- Juga membaca output syscall `perf script`, `ftrace` dan `perf trace`
  (pasangan enter/exit dan baris satu-call dideteksi otomatis).
- Membaca dari stdin dengan `-`, jadi sumber journald, SSH, Docker atau HTTP
  bisa di-pipe.
- Menjalankan perintah di bawah strace dari UI (atau `--run` di CLI) dan
  membuka hasilnya.
- Menggabungkan beberapa trace: beberapa path, multi-select di dialog buka,
  atau drop bersama; digabung urut waktu.
- Drag and drop file trace ke jendela, atau jelajahi trace demo bawaan.
- Progress bar saat trace besar dibuka, dengan tombol cancel yang menghentikan
  parsing.
- Tabel event virtualized dengan waktu, pid, syscall, args, hasil dan durasi.
- Klik header kolom untuk sortir; klik lagi untuk membalik, ketiga kali untuk
  menghapus. Seret tepi header untuk mengubah lebar kolom.
- Navigasi keyboard: `j`/`k` atau panah untuk bergerak, `[`/`]` untuk lompat
  antar event dari satu file descriptor, `1`-`4` untuk tab, `/` untuk filter,
  `m` untuk man page syscall terpilih, `?` bantuan, `Esc` menutup. Setiap shortcut global bisa di-rebind.
- Filter: teks bebas (syscall, args/path, pid), filter field (`pid:`,
  `syscall:`, `path:`, `errno:`, `cat:`, `time:`, `fd:`), eksklusi `-istilah`,
  errors only, durasi minimum; awalan `?` mencari tanpa menyempitkan tabel
  (baris yang cocok di-highlight dan `n`/`N` loncat antar match).
- Panel detail dengan args terurai, nilai kembali, flags, hex dump argumen
  buffer, salin dan tutup; stack `-k` didaftar di sana dan diresolusi ke baris
  sumber bila modulnya masih punya debug info.
- Timeline per thread dengan zoom dan pan, diwarnai per kategori syscall,
  dilabeli nama thread (`prctl(PR_SET_NAME)`) bila thread menamai dirinya.
- Flame graph dari stack `strace -k`, dibobot durasi syscall.
- Ringkasan syscall per jumlah, total waktu dan jumlah error, temuan bahasa
  awam ("what stands out": porsi waktu menunggu, kontensi futex per alamat,
  probing ENOENT, loop EAGAIN, jeda hening, kredensial di argumen, churn mmap, clock yang lewat vDSO), plus process
  tree (dari return clone/fork), file descriptor terbuka hasil replay anotasi
  `-y` (yang bocor, yang dibuka berulang dan byte baca/tulis per file
  ditandai), aktivitas network (peer connect/accept, nama query DNS), baris
  gagal parse beserta alasannya, dan tabel `strace -c` bawaan trace
  dibandingkan dengan hitungan kita bila ada.
- Tab Diff membandingkan trace terbuka dengan trace kedua, per syscall dan
  sebagai sequence diff (LCS) yang sudah disejajarkan, dengan navigasi antar
  blok yang berubah. `--compare other.log` memuatnya dari CLI.
- Workspace multi-trace: `w` membuka jendela baru dengan trace sendiri
  (filter, pilihan dan tampilan masing-masing).
- Bookmark (`b` atau tombol bintang) dan saved filter yang bisa dipakai ulang.
- Catatan per event, disimpan per trace, dengan filter notes-only.
- Dialog buka/ekspor lewat portal desktop; ekspor CSV, JSON, Markdown, laporan
  HTML mandiri (dengan filter di halaman), atau Chrome trace-event JSON untuk
  chrome://tracing dan Perfetto, dari event yang terfilter.
- Settings (tema dan warna, kepadatan baris, ukuran teks, delay tooltip,
  shortcut keyboard, lebar kolom, ukuran dan posisi jendela, bookmark, catatan,
  saved filter, recent files) dengan kotak pencarian, disimpan di
  `~/.config/syslumen/config.json` - lihat
  [docs/configuration.md](docs/configuration.md).
- Tooltip di setiap kontrol dan panel bantuan untuk pemula.
- Parser toleran: baris tak dikenal dihitung, bukan fatal, dan ringkasannya
  menampilkan baris pertama yang gagal beserta alasannya.

## Build

Butuh Rust 1.100 atau lebih baru dan desktop Linux dengan Wayland atau X11
serta dukungan Vulkan.

```sh
cargo build --release
```

Pasang dari crates.io:

```sh
cargo install syslumen
```

Pasang desktop entry dan ikon untuk user saat ini:

```sh
./packaging/install.sh
```

AppImage dan tarball siap pakai terlampir di halaman release GitHub; setiap
release juga menyertakan file `SHA256SUMS`.
Atau bangun sendiri:

```sh
./packaging/build-tarball.sh
./packaging/build-appimage.sh
```

## Pemakaian

Ambil trace:

```sh
strace -f -tt -T -y -o trace.log ./your-program
```

Buka:

```sh
syslumen trace.log
```

Buka tampilan tertentu:

```sh
syslumen --tab timeline trace.log   # events | timeline | summary | diff | flame
syslumen --sort duration:desc trace.log
syslumen --filter "openat -ENOENT" --min-duration 100 trace.log
syslumen --errors trace.log
syslumen --compare other.log trace.log
syslumen --run "ls /etc"
syslumen --export markdown events.md trace.log   # csv | json | markdown | html | chrome
```

### Dari pipe atau sumber remote

`-` membaca trace dari stdin, jadi perintah apa pun bisa memberi input:

```sh
ssh host cat /var/log/app.log | syslumen -
docker exec app cat /tmp/trace.log | syslumen -
journalctl -o cat ... | syslumen -
curl -s https://example.com/trace.log | syslumen -
```

Cetak ringkasan terminal (headless, berguna untuk skrip):

```sh
syslumen --summary trace.log
syslumen --summary trace.log --json
```

Set `SYSLUMEN_LOG=1` (atau `info`, `warn`, `error`, `debug`) untuk mencetak
diagnostik ke stderr, atau `SYSLUMEN_LOG_FILE=/path/log.txt` untuk menulisnya
ke file.

### Panduan dengan trace nyata

Trace sebuah perintah kecil dan baca hasilnya:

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

`syslumen walk.log` membuka trace yang sama di GUI, tempat tab events,
timeline, summary, diff dan flame membacanya.

Flag strace yang didukung: `-f`, `-tt` atau `-ttt`, `-r`, `-T`, `-y` atau
`-yy`, dan `-k` (baris stack-nya tetap menempel pada syscall-nya). Timestamp
wajib ada; tanpa `-tt`/`-ttt`/`-r` baris tidak bisa ditempatkan dalam waktu.

Output `perf script`, `ftrace` dan `perf trace` dideteksi otomatis. Pasangan
enter/exit dipasangkan per pid; baris `perf trace` sudah membawa durasi dan
nilai return-nya. Path, pid dan timestamp dibaca apa adanya dari trace.

## Demo

Tur bercaption 21 detik dari layar utama: [docs/tour.mp4](docs/tour.mp4)

Ini slideshow dari screenshot asli, bukan rekaman interaksi langsung.

## Screenshot

Layar sambutan (drop file atau buka demo):

![Welcome](docs/welcome.png)

Tabel event:

![Events](docs/events.png)

Panel detail:

![Events and detail](docs/detail.png)

Timeline per thread:

![Timeline](docs/timeline.png)

Ringkasan:

![Summary](docs/summary.png)

Flame graph (dari stack `strace -k`):

![Flame graph](docs/flame.png)

Panel bantuan:

![Help](docs/help.png)

Diff:

![Diff](docs/diff.png)

Settings:

![Settings](docs/settings.png)

## Cara kerjanya

Parser menyimpan span byte ke teks trace asli alih-alih menyalin string
argumen, dan memasangkan baris unfinished/resumed per thread. UI menyimpan
indeks visible yang sudah dihitung dan hanya merender baris yang terlihat.
Lihat `src/model/parser.rs` untuk grammar baris dan `src/app/` untuk tampilan.

## Performa

Diukur di mesin Linux 16-core dengan build release (`--summary`, yang menjalankan
parser dan agregasi penuh):

| Trace | Baris | Waktu parse | Peak RSS |
|---|---|---|---|
| 133 MB | 1.47 jt | 0,6 s | 383 MB |

Memori tumbuh linear (sekitar 2,9x ukuran file), jadi trace 1,5 GB butuh
sekitar 4,4 GB RAM - aplikasi memperingatkan sebelum membukanya.

## Ekspor

CSV, JSON, Markdown, HTML dan Chrome trace dijelaskan dengan contoh di
[docs/exports.md](docs/exports.md).

## Troubleshooting

Masalah umum (tabel kosong, argumen terpotong, file raksasa, display headless,
stack hilang) dijawab di [docs/faq.md](docs/faq.md).

## Roadmap

Lihat [ROADMAP.md](ROADMAP.md) untuk rencana berikutnya.

## Lisensi

MIT.
