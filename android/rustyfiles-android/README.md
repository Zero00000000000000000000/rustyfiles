# RustyFiles for Android (Rust + Slint)

This is a separate Android application crate. It does not modify the existing Windows/macOS crates or the root Cargo workspace.

## Design

- Rust application and filesystem logic; no Kotlin or Java application source.
- Slint UI using its Android Activity backend and Android NativeActivity.
- Reuses the repository's `rf-archive` crate for archive listing and extraction.
- Android target: `aarch64-linux-android` (ARM64), minimum API 26.
- Separate crate under `android/rustyfiles-android`; desktop builds remain on their existing paths.

## Build prerequisites

Install Rust, Android SDK, Android NDK r30+, and the ARM64 Rust target. Set `ANDROID_HOME` and `ANDROID_NDK_ROOT`.

```sh
rustup target add aarch64-linux-android
cargo install cargo-apk2
cd android/rustyfiles-android
cargo apk2 build --target aarch64-linux-android --lib --release
```

The APK is emitted under `target/release/apk/`.

## Current implementation status

The first port milestone provides a Slint mobile shell, directory listing, sorting, filtering, navigation, folder creation, deletion, rename, copy, move, archive detection/listing, and archive extraction. Copy and move reject existing destinations; recursive directory copy skips symbolic links. Archive extraction uses the existing archive engine's path validation and collision-safe behavior.

**Storage access limitation:** Android 11+ restricts direct filesystem access to shared storage. This initial milestone starts from the external-storage path when the process can access it, otherwise it falls back to the app's available home/current directory. A proper Storage Access Framework document-tree grant and URI-backed file operations are required before this can be considered a complete Android storage browser. Do not treat this milestone as a finished release APK.

Archive member navigation/extraction, previews, and Android shared-storage integration remain follow-up work. These are deliberately not represented as implemented yet.
