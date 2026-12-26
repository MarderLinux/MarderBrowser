# Marder Browser Engine

An experimental browser with a Rust HTML reader, document layout and software painting. It does not use a system web view or another browser engine. It is not suitable for sensitive browsing. Password storage and JavaScript are unavailable.

## Run

Install a Rust toolchain or use the portable toolchain described below. From this directory:

    cargo run -p marder-browser
    cargo run -p marder-browser -- --file example.html
    cargo run -p marder-browser -- --url https://example.org/
    cargo run -p marder-browser -- --snapshot home.ppm
    cargo test --workspace --locked

The window requires a desktop and a display server. Linux uses X11. Scroll with the mouse wheel and press Escape to close. HTTPS uses the certificate verification provided by rustls. The explicit file option reads only the file selected at startup.

On this Windows workspace, run `./run-windows.ps1` from the engine directory. Use `-Action test`, `-File example.html`, or `-Url https://example.org/` as needed. For a snapshot, use `-Action snapshot -File PATH.ppm`. The conversion script in `tools/` converts that snapshot to PNG.

The executable also accepts `--check-file PATH`, `--check-url HTTPS_URL`, and `--smoke-window` for automated checks. The window smoke check closes after two seconds.

The Windows GNU distribution from Rust can be unpacked locally. Copy the contents of the `rustc`, `cargo`, `rust-std-x86_64-pc-windows-gnu` and `rust-mingw` component directories into one portable directory, preserving their relative paths. The local Windows script also uses the portable LLVM-MinGW 20261215 UCRT x86_64 release for C compilation and linking. Verify both archives against their official published SHA-256 values before unpacking. Set `CARGO_HOME` and `CARGO_TARGET_DIR` to project directories before building.

The script supplies the Rust distribution's GCC runtime libraries to LLVM-MinGW. The bundled Rust linker alone could not find `crt2.o` in the tested portable setup. The Windows checks passed with Rust 1.101.0 and LLVM-MinGW 20261215. Linux is covered by the GitHub workflow once pushed.

## Current limits

The reader supports a small subset of HTML. Headings, paragraphs, lists and links are displayed. CSS, scripts, images within pages, forms, cookies, tabs and an editable address bar are not implemented. UTF-8 is assumed. The parser is not an implementation of the complete HTML parsing standard. Pages are limited to 2 MiB, 50,000 tokens and 128 levels. Network requests time out and redirects must remain HTTPS.

The home background photographs are user-provided Marder images. They are selected by local time. The home snapshot uses the same software renderer as the window. Screen capture does not verify the native window itself.
