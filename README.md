# clipcli

Helper clipboard dan hotkey aman untuk terminal Windows.  
Safe clipboard and hotkey helper for Windows terminals.

[Bahasa Indonesia](#bahasa-indonesia) | [English](#english)

---

## Bahasa Indonesia

### Tentang

`clipcli` adalah utilitas ringan berbahasa Rust yang menggunakan Win32 API native untuk mempermudah copy dan paste teks di terminal Windows dengan aman. Aplikasi ini mencegah eksekusi perintah multi-baris secara tidak sengaja, menyaring karakter kontrol berbahaya, dan menyediakan ikon System Tray untuk pemakaian harian tanpa mengganggu aplikasi lain.

### Fitur Utama & Keamanan

- **Copy universal (`Ctrl+Alt+C`)**: Menyalin teks yang sedang diseleksi di terminal, lalu otomatis mengambil teks yang terlihat di layar terminal via Windows UI Automation, atau fallback ke `Ctrl+Shift+C` jika UI Automation tidak tersedia.
- **Paste aman (`Ctrl+Alt+V`)**:
  - Menyaring karakter kontrol/escape berbahaya (`C0`, `DEL`, `C1`) sambil tetap mempertahankan tab dan baris baru sesuai mode.
  - Teks 1 baris langsung ditempel ke terminal aktif tanpa menekan `Enter`.
  - Teks multi-baris (atau mengandung newline) memunculkan dialog konfirmasi dengan pratinjau:
    - **Yes**: Jalankan baris per baris (mengirim `Enter` tiap baris) dan otomatis berhenti jika fokus jendela berpindah.
    - **No**: Gabungkan dan tempel sebagai 1 baris tanpa `Enter` (aman untuk prompt chat / `agy CLI` atau untuk diedit dulu).
    - **Cancel**: Batalkan paste.
- **Paste cepat 1 baris (`Ctrl+Alt+Shift+V`)**: Menggabungkan teks multi-baris menjadi 1 baris dan langsung menempelkannya tanpa `Enter`.
- **Allowlist terminal**: Hotkey hanya mengirim input saat jendela aktif termasuk terminal yang diizinkan:
  - `WindowsTerminal.exe`
  - `OpenConsole.exe`
  - `conhost.exe`
  - `cmd.exe`
  - `powershell.exe`
  - `pwsh.exe`
  - `Code.exe`
- **Hormati password manager**: Melewati pembacaan clipboard jika terdapat format `ExcludeClipboardContentFromMonitorProcessing`.
- **Pengaman tambahan**: Batas maksimal 8.192 karakter per paste, kunci *single-instance* agar daemon tidak berjalan ganda, dan ikon System Tray (Status, Cara Pakai, Jeda/Lanjutkan Hotkey, Keluar).

### Instalasi / Build Step-by-Step

#### Opsi A: Unduh `.exe` Siap Pakai (Releases)

1. Buka halaman [Releases](https://github.com/zaki-fs/clipcli/releases).
2. Unduh `clipcli.exe` (dan opsional `clipcli.exe.sha256`) dari rilis terbaru.
3. Opsional — verifikasi checksum SHA-256 di PowerShell sebelum menjalankan file:

   ```powershell
   Get-FileHash .\clipcli.exe -Algorithm SHA256
   Get-Content .\clipcli.exe.sha256
   ```

4. Jalankan `clipcli.exe` dengan double-click untuk langsung masuk ke mode System Tray.

#### Opsi B: Build dari Source Code

**Prasyarat:**
- Windows (target x86_64/Windows Win32)
- Git
- Rust toolchain stable (`>= 1.85`, karena memakai Rust Edition `2024`)

**Langkah:**

```powershell
git clone https://github.com/zaki-fs/clipcli.git
cd clipcli
cargo test
cargo build --release
```

Hasil binary berada di `target\release\clipcli.exe`.

### Cara Pakai

#### Mode System Tray (Default)

- Double-click `clipcli.exe` atau jalankan `clipcli tray` untuk mengaktifkan ikon di System Tray (cek ikon panah `^` di pojok kanan bawah taskbar).
- **Double-click ikon tray**: Membuka dialog ringkasan *Cara Pakai*.
- **Klik kanan ikon tray**: Menampilkan status mode (`[User]` / `[Admin]`), daftar hotkey, menu **Cara Pakai...**, **Jeda Hotkey** / **Lanjutkan Hotkey**, dan **Keluar**.

#### Daftar Hotkey (Khusus Terminal)

| Hotkey | Fungsi |
| :--- | :--- |
| `Ctrl+Alt+C` | Copy universal dari terminal (seleksi -> layar terlihat via UIA -> `Ctrl+Shift+C`) |
| `Ctrl+Alt+V` | Paste aman (1 baris langsung tempel; multi-baris munculkan dialog konfirmasi) |
| `Ctrl+Alt+Shift+V` | Paste cepat 1 baris tanpa `Enter` (aman untuk prompt chat / `agy CLI`) |

> **Catatan:** Tekan hotkey lalu segera lepaskan tombol modifier (`Ctrl`, `Alt`, `Shift`, `Win`) agar `SendInput` berjalan bersih. Di aplikasi biasa (browser, Notepad, dll.) tetap gunakan `Ctrl+C` dan `Ctrl+V` seperti biasa.

#### Perintah CLI

| Perintah | Deskripsi |
| :--- | :--- |
| `clipcli [tray]` | Menjalankan daemon System Tray (default saat double-click). |
| `clipcli watch` | Menjalankan pemantau hotkey langsung di terminal (tekan `Ctrl+C` untuk berhenti). |
| `clipcli status` | Menampilkan status daemon, mode User/Admin, lokasi binary, dan panduan instalasi Admin. |
| `clipcli read` | Membaca clipboard dengan sanitasi dan menolak teks multi-baris. |
| `clipcli read --single-line` | Membaca clipboard lalu menggabungkan multi-baris menjadi 1 baris. |
| `clipcli read --allow-multiline` | Membaca clipboard dengan normalisasi newline (`\n`) dan sanitasi karakter kontrol. |
| `clipcli write <teks...>` | Menulis teks langsung ke clipboard Windows. |
| `clipcli help` | Menampilkan ringkasan pemakaian dan hotkey. |

#### Tips `agy CLI` & Riwayat Clipboard (`Win+V`)

- Di `agy CLI`, tombol `Ctrl+V` dipakai untuk memeriksa media (gambar/video). Untuk menempel teks, gunakan `Ctrl+Shift+V`, `Shift+Insert`, klik kanan, atau hotkey `clipcli`.
- Untuk menempel teks lama dari riwayat clipboard: tekan `Win+V` -> pilih teks yang diinginkan -> tempel menggunakan `Ctrl+Shift+V`, klik kanan, atau hotkey `clipcli`.
- Saat berada di prompt chat / `agy CLI`, gunakan `Ctrl+Alt+Shift+V` atau pilih **No** jika dialog konfirmasi multi-baris muncul (jangan pilih **Yes** agar tiap baris tidak langsung dikirim sebagai pesan terpisah).

### Mode Administrator & Auto-Start (Opsional)

Karena proteksi keamanan Windows (UIPI), proses user biasa tidak dapat mengirim input ke jendela terminal yang berjalan sebagai Administrator.

Jika Anda sering memakai terminal Administrator:
1. Jangan jalankan mode Admin dari folder user yang mudah dimodifikasi untuk auto-start. Salin binary release ke folder `C:\Program Files\clipcli\`:

   ```powershell
   # Jalankan di PowerShell Administrator
   New-Item -ItemType Directory -Force "C:\Program Files\clipcli"
   Copy-Item ".\target\release\clipcli.exe" "C:\Program Files\clipcli\clipcli.exe" -Force
   Start-Process "C:\Program Files\clipcli\clipcli.exe" -ArgumentList tray -WindowStyle Hidden
   ```

2. Opsional — daftarkan auto-start saat login dengan hak tinggi:

   ```powershell
   # Jalankan di PowerShell Administrator
   schtasks /Create /TN "clipcli" /TR "\"C:\Program Files\clipcli\clipcli.exe\" tray" /SC ONLOGON /RL HIGHEST /F
   ```

Anda dapat mengecek status keamanan path kapan saja dengan `clipcli status`.

### Rilis `.exe` Otomatis (Maintainer)

Repositori ini dilengkapi workflow GitHub Actions di [`.github/workflows/release.yml`](.github/workflows/release.yml). Untuk merilis binary `.exe` dan checksum `.sha256` baru secara otomatis ke halaman GitHub Releases:

```bash
git tag v0.1.0
git push origin v0.1.0
```

Workflow juga dapat dijalankan manual dari tab **Actions -> Release Windows Binary -> Run workflow** untuk menghasilkan build artifact.

---

## English

### About

`clipcli` is a lightweight Rust utility built on native Win32 APIs to make copying and pasting in Windows terminals safer. It prevents accidental execution of multiline commands, strips dangerous control/escape characters, and provides a System Tray icon for everyday use without interfering with non-terminal apps.

### Key Features & Safety

- **Universal copy (`Ctrl+Alt+C`)**: Copies active terminal selection, falls back to visible terminal screen text via Windows UI Automation, and finally falls back to sending `Ctrl+Shift+C` if UI Automation returns no text.
- **Safe paste (`Ctrl+Alt+V`)**:
  - Strips dangerous control and escape characters (`C0`, `DEL`, `C1`) while preserving tabs/newlines per mode.
  - Single-line clipboard text is pasted immediately into the focused terminal without pressing `Enter`.
  - Multiline clipboard text (or trailing newlines) opens a confirmation dialog with a preview:
    - **Yes**: Execute line by line (sends `Enter` after each line) and aborts automatically if window focus changes.
    - **No**: Collapse and paste as a single line without `Enter` (safe for chat prompts / `agy CLI` or editing before execution).
    - **Cancel**: Abort paste.
- **Fast single-line paste (`Ctrl+Alt+Shift+V`)**: Collapses multiline clipboard text into a single line and pastes it without `Enter`.
- **Terminal allowlist**: Hotkeys only operate when the foreground window matches an allowed terminal process:
  - `WindowsTerminal.exe`
  - `OpenConsole.exe`
  - `conhost.exe`
  - `cmd.exe`
  - `powershell.exe`
  - `pwsh.exe`
  - `Code.exe`
- **Password manager awareness**: Skips reading the clipboard when the `ExcludeClipboardContentFromMonitorProcessing` format is present.
- **Additional safeguards**: 8,192-character limit per paste, single-instance mutex guard, and a System Tray icon (Status, Usage Help, Pause/Resume Hotkeys, Exit).

### Step-by-Step Installation / Build

#### Option A: Download Prebuilt `.exe` (Releases)

1. Open the [Releases](https://github.com/zaki-fs/clipcli/releases) page.
2. Download `clipcli.exe` (and optionally `clipcli.exe.sha256`) from the latest release.
3. Optional — verify the SHA-256 checksum in PowerShell before running:

   ```powershell
   Get-FileHash .\clipcli.exe -Algorithm SHA256
   Get-Content .\clipcli.exe.sha256
   ```

4. Double-click `clipcli.exe` to start in System Tray mode.

#### Option B: Build from Source

**Prerequisites:**
- Windows
- Git
- Stable Rust toolchain (`>= 1.85`, required for Rust Edition `2024`)

**Steps:**

```powershell
git clone https://github.com/zaki-fs/clipcli.git
cd clipcli
cargo test
cargo build --release
```

The compiled executable will be generated at `target\release\clipcli.exe`.

### Usage

#### System Tray Mode (Default)

- Double-click `clipcli.exe` or run `clipcli tray` to launch the System Tray icon (check the `^` overflow arrow near the bottom-right taskbar clock if hidden).
- **Double-click tray icon**: Opens the *Usage Help* dialog.
- **Right-click tray icon**: Shows current mode (`[User]` / `[Admin]`), hotkey hints, **Cara Pakai...** (Usage Help), **Jeda Hotkey** / **Lanjutkan Hotkey** (Pause/Resume), and **Keluar** (Exit).

#### Hotkeys (Terminal-Only)

| Hotkey | Action |
| :--- | :--- |
| `Ctrl+Alt+C` | Universal terminal copy (selection -> visible UIA screen -> `Ctrl+Shift+C`) |
| `Ctrl+Alt+V` | Safe paste (single-line pastes directly; multiline opens confirmation dialog) |
| `Ctrl+Alt+Shift+V` | Fast single-line paste without `Enter` (safe for chat / `agy CLI` prompts) |

> **Note:** Press a hotkey and release all modifier keys (`Ctrl`, `Alt`, `Shift`, `Win`) promptly so `SendInput` can type cleanly. Inside regular desktop apps (browsers, Notepad, etc.), continue using standard `Ctrl+C` and `Ctrl+V`.

#### CLI Commands

| Command | Description |
| :--- | :--- |
| `clipcli [tray]` | Starts the System Tray daemon (default when double-clicked). |
| `clipcli watch` | Runs the hotkey listener directly in the console (press `Ctrl+C` to stop). |
| `clipcli status` | Displays daemon status, User/Admin elevation, binary path, and Admin install guide. |
| `clipcli read` | Reads sanitized clipboard text and rejects multiline content. |
| `clipcli read --single-line` | Reads clipboard text and collapses multiple lines into one line. |
| `clipcli read --allow-multiline` | Reads sanitized clipboard text with normalized `\n` newlines. |
| `clipcli write <text...>` | Writes text directly to the Windows clipboard. |
| `clipcli help` | Prints CLI usage and hotkey hints. |

#### Tips for `agy CLI` & Clipboard History (`Win+V`)

- In `agy CLI`, `Ctrl+V` checks for media attachments (images/video). To paste plain text, use `Ctrl+Shift+V`, `Shift+Insert`, right-click, or `clipcli` hotkeys.
- To paste an older item from Windows Clipboard History: press `Win+V` -> select the text entry -> paste using `Ctrl+Shift+V`, right-click, or `clipcli`.
- Inside chat / `agy CLI` prompts, use `Ctrl+Alt+Shift+V` or choose **No** if the multiline dialog appears (avoid **Yes** so lines are not submitted individually).

### Administrator Mode & Auto-Start (Optional)

Due to Windows User Interface Privilege Isolation (UIPI), a standard-privilege process cannot send simulated input to elevated (Administrator) terminal windows.

If you frequently work in elevated terminals:
1. Avoid running elevated auto-start binaries from user-writable folders. Copy the release executable to `C:\Program Files\clipcli\`:

   ```powershell
   # Run in an Administrator PowerShell
   New-Item -ItemType Directory -Force "C:\Program Files\clipcli"
   Copy-Item ".\target\release\clipcli.exe" "C:\Program Files\clipcli\clipcli.exe" -Force
   Start-Process "C:\Program Files\clipcli\clipcli.exe" -ArgumentList tray -WindowStyle Hidden
   ```

2. Optional — register elevated auto-start on logon:

   ```powershell
   # Run in an Administrator PowerShell
   schtasks /Create /TN "clipcli" /TR "\"C:\Program Files\clipcli\clipcli.exe\" tray" /SC ONLOGON /RL HIGHEST /F
   ```

Run `clipcli status` at any time to verify daemon status and install path safety.

### Automated `.exe` Releases (Maintainers)

This repository includes [`.github/workflows/release.yml`](.github/workflows/release.yml). Pushing any tag starting with `v` runs `cargo test --locked`, builds `clipcli.exe`, generates `clipcli.exe.sha256`, and publishes a GitHub Release automatically:

```bash
git tag v0.1.0
git push origin v0.1.0
```

You can also trigger a manual build from **Actions -> Release Windows Binary -> Run workflow** to download the workflow artifact without creating a release tag.

---

## License

MIT License — see [LICENSE](LICENSE).
