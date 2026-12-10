# Book of Praise

A GTK4 desktop application, written in Rust, for showing psalms and hymns as
projected slides. Sheet music is generated from the LilyPond sources in
`lilypond/`.

Prebuilt downloads are on the
[releases page](https://github.com/WHCanRC-Media/BookofPraise/releases/latest).
See [`doc/userguide.adoc`](doc/userguide.adoc) for how to use the app.

## Requirements

- Rust 1.85 or newer (the crate uses the 2024 edition)
- GTK 4.8 or newer, with its development files
- `pkg-config` and a C toolchain
- GNU FreeSerif font, used for the lyrics
- LilyPond 2.24 or newer (optional). If LilyPond is not on your `PATH`, the
  app offers to download it on first use.

## Building on Linux

These instructions are for Debian 12 or newer and Ubuntu 23.04 or newer;
older releases ship a GTK older than 4.8.

### 1. Install dependencies

```sh
sudo apt update
sudo apt install build-essential pkg-config libgtk-4-dev fonts-freefont-ttf git curl
```

Optionally install LilyPond with `sudo apt install lilypond`, or let the app
download it.

### 2. Install Rust

The `rustc` package in Debian and Ubuntu is often too old for the 2024
edition, so install Rust with [rustup](https://rustup.rs):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

### 3. Build and run

```sh
git clone https://github.com/WHCanRC-Media/BookofPraise.git
cd BookofPraise
cargo build --release
./target/release/bop
```

Run the app from the repository root: it reads the songs from `./lilypond`.
For a debug build, use `cargo run`.

## Building on Windows

On Windows the app builds with the MSYS2 UCRT64 toolchain, which supplies
GTK4, Rust, `pkg-config` and `windres` (used to embed the app icon).

### 1. Install MSYS2

Download and run the installer from [msys2.org](https://www.msys2.org), keeping
the default location `C:\msys64`. Then open **MSYS2 UCRT64** from the Start menu
and update the package database:

```sh
pacman -Syu
```

If the shell closes during the update, reopen **MSYS2 UCRT64** and run
`pacman -Syu` again.

### 2. Install dependencies

In the **MSYS2 UCRT64** shell:

```sh
pacman -S --needed \
  mingw-w64-ucrt-x86_64-gtk4 \
  mingw-w64-ucrt-x86_64-rust \
  mingw-w64-ucrt-x86_64-pkg-config \
  mingw-w64-ucrt-x86_64-binutils \
  git zip unzip
```

> [!WARNING]
> **Do not mix this with a `rustup` (MSVC) installation.** The build has to
> use the MSYS2 `cargo` so that it links against the MSYS2 GTK libraries.
> If you also have rustup installed, check that `which cargo` in the MSYS2
> UCRT64 shell prints `/ucrt64/bin/cargo`.

Install the FreeSerif font: download `FreeSerif.ttf`, for example from the
Debian [`fonts-freefont-ttf`](https://packages.debian.org/sid/fonts-freefont-ttf)
package, then right-click it and choose **Install**. The Windows installer
does this step for you.

### 3. Build and run

Still in the **MSYS2 UCRT64** shell:

```sh
git clone https://github.com/WHCanRC-Media/BookofPraise.git
cd BookofPraise
cargo build --release
./target/release/bop.exe
```

The build copies the GTK DLLs it needs into `target/release/`. Run the app
from the repository root so that it finds `./lilypond`.

### 4. Portable folder and installer (optional)

To make a folder you can copy to another PC, collect the executable, the DLLs
and the GTK runtime data:

```sh
mkdir -p dist/lib dist/share/glib-2.0
cp target/release/bop.exe target/release/*.dll dist/
cp -r /ucrt64/lib/gdk-pixbuf-2.0 dist/lib/
cp -r /ucrt64/share/glib-2.0/schemas dist/share/glib-2.0/
```

To build `BookOfPraise-Setup.exe`, install [Inno Setup 6](https://jrsoftware.org/isinfo.php),
copy `FreeSerif.ttf` into `installer/fonts/`, then run:

```sh
MSYS2_ARG_CONV_EXCL='*' "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" \
  /DAppVersion=0.0.0-dev installer/installer.iss
```

The installer is written to `installer/output/`.

## Release builds with auto-update

The official releases are built with `--features auto-update`. With this
feature the app downloads song updates from GitHub into its data directory
instead of reading `./lilypond`, and can share song edits as pull requests.
Pull requests are opened by the `book-of-praise-editor` GitHub App, whose ID
and private key are baked in at compile time:

```sh
BOP_APP_ID=<app id> BOP_APP_PRIVATE_KEY="$(cat <key>.pem)" \
  cargo build --release --features auto-update
```

Local builds do not need this feature. CI builds both platforms in
[`.github/workflows/build.yml`](.github/workflows/build.yml), reading the
`BOP_APP_ID` and `BOP_APP_PRIVATE_KEY` repository secrets.

To check the app credentials without building a release:

```sh
BOP_APP_ID=<app id> BOP_APP_PRIVATE_KEY_FILE=<key>.pem cargo test -- --ignored
```

## Updates

Release builds check the latest GitHub release at startup and can update both
the songs and the program itself.

- Each release publishes `songs.zip`, a `manifest.json` describing the release
  (app version, song version, song data format and the SHA-256 of every
  download), and `manifest.json.sig`, an ed25519 signature of the manifest.
- The app accepts a manifest only if the signature matches the public key in
  [`assets/update_public_key.txt`](assets/update_public_key.txt), and every
  download only if it matches the manifest.
- The private key is the `BOP_SIGNING_KEY` secret in the repository's
  `release` environment, which only `master` can use. Keep an offline backup:
  if it is lost, a new key means shipping a new public key, and every install
  must be updated by hand once.
- The app version comes from the last commit that touched the program
  ([`.github/app_version.sh`](.github/app_version.sh)), so song-only releases
  don't offer an app update.
- Raise [`data_format.txt`](data_format.txt) and `SUPPORTED_DATA_FORMAT` in
  `src/manifest.rs` together when the song files change in a way older
  versions can't read; older versions then skip those songs until their app is
  updated.
- Song updates are unpacked to a staging folder and swapped in; the previous
  songs are kept as `lilypond.prev` in the data folder. If songs were edited
  locally and not shared, the app asks before replacing them.
- App updates are downloaded in the background and installed when the app
  closes: the installer runs silently on Windows, and on Linux the program is
  replaced in place, with the previous one kept as `bop.old`. A Linux update
  that fails to start twice is rolled back. Portable Windows copies only show
  a download link.

To try updates against a local test release, build with
`BOP_UPDATE_PUBLIC_KEY=<base64 test public key>` and `BOP_APP_VERSION=<version>`,
then run with `--update` and `BOP_RELEASE_URL=http://127.0.0.1:<port>/releases`.

## User guide

The PDF user guide is built with `asciidoctor-pdf`:

```sh
gem install asciidoctor-pdf
asciidoctor-pdf doc/userguide.adoc -o BookOfPraise-UserGuide.pdf
```
