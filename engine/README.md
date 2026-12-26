# Marder Browser Engine

An experimental browser with an engine of its own in Rust: HTML reader, styles, layout and software painting. It does not use a system web view or another browser engine. Scripts run in the finished JavaScript engine Boa, everything they see of the page is written here. It is not suitable for sensitive browsing, and passwords are not stored.

## Run

Install a Rust toolchain or use the portable toolchain described below. From this directory:

    cargo run -p marder-browser
    cargo run -p marder-browser -- --file example.html
    cargo run -p marder-browser -- --url https://example.org/
    cargo run -p marder-browser -- --snapshot home.ppm
    cargo test --workspace --locked

The window requires a desktop and a display server. Linux uses X11. Scroll with the mouse wheel. Escape dismisses the address editor or closes the window. HTTPS uses the certificate verification provided by rustls. The explicit file option reads only the file selected at startup.

Click the address field or press Ctrl+L to edit an address. Enter opens it. Ctrl+T opens a tab, Ctrl+W closes it, and Ctrl+Tab switches tabs. Alt+Left and Alt+Right navigate history. F5 or Ctrl+R reloads. Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V work in the address field. Clipboard access occurs only after a shortcut.

On this Windows workspace, run `./run-windows.ps1` from the engine directory. Use `-Action test`, `-File example.html`, or `-Url https://example.org/` as needed. For a snapshot, use `-Action snapshot -File PATH.ppm`. The conversion script in `tools/` converts that snapshot to PNG.

The built executable accepts an HTTPS address directly, for example `marder-browser https://example.org/`. The Linux font search includes `/usr/share/fonts/dejavu/DejaVuSans.ttf` and its bold variant.

The executable also accepts `--check-file PATH`, `--check-url HTTPS_URL`, and `--smoke-window` for automated checks. The window smoke check closes after two seconds.

The Windows GNU distribution from Rust can be unpacked locally. Copy the contents of the `rustc`, `cargo`, `rust-std-x86_64-pc-windows-gnu` and `rust-mingw` component directories into one portable directory, preserving their relative paths. The local Windows script also uses the portable LLVM-MinGW 20261215 UCRT x86_64 release for C compilation and linking. Verify both archives against their official published SHA-256 values before unpacking. Set `CARGO_HOME` and `CARGO_TARGET_DIR` to project directories before building.

The script supplies the Rust distribution's GCC runtime libraries to LLVM-MinGW. The bundled Rust linker alone could not find `crt2.o` in the tested portable setup. The Windows checks passed with Rust 1.101.0 and LLVM-MinGW 20261215. Linux is covered by the GitHub workflow once pushed.

## Current limits

The reader supports a large part of HTML, but is no implementation of the complete standard. Styles, scripts, pictures (JPEG, PNG, WebP, GIF, SVG) and data are only loaded over HTTPS, with limits for their size, number and time. UTF-8 is assumed. Pages are limited in size, tokens and depth.

Tabs are limited to eight and each tab retains up to sixteen history entries. Navigation runs in a background worker, with one network navigation at a time. Failed HTTPS requests show a Marder error page. Use `--snapshot-browser PATH.ppm` to render the browser example with two tabs.

The page deadline is 15 seconds across redirects and subresources. The interface and command-line check enforce the deadline even if the operating system's DNS resolver is still blocked. A blocked worker cannot be forcibly interrupted, so another network navigation waits for it to return. The local stalled-peer check is available as `python tools/check_timeout.py PATH_TO_MARDER_BROWSER`.

The current response from example.org contains its title in the document head and a paragraph in the body. It does not contain a body heading or a link. The test suite also checks a separate HTML fixture with a heading and link.

## CSS

The engine reads style elements, inline declarations and up to eight same-origin HTTPS stylesheets. Linked stylesheets in local files are skipped. The combined stylesheet limit is 64 KiB. Type, class, ID and descendant selectors support source order, specificity and `!important`. Text color, font size, generic font families, weight and line height inherit. Block and inline layout support margins, padding, solid borders, background colors and visibility through `display: none`.

Lengths support pixels, em and rem within bounded ranges. The engine has no media queries, margin collapsing or general CSS error recovery. Inline decorations are approximated across wrapped lines. The sample in `example.html` exercises the supported subset. Use `--snapshot-css PATH.ppm` to render it without opening a window.

The home background photographs are user-provided Marder images. They are selected by local time. The home snapshot uses the same software renderer as the window. Screen capture does not verify the native window itself.

## Flexbox

The engine supports block flex containers with row or column direction, a single gap, and start, center or end alignment. Row justification also supports space-between. Item widths can be specified in pixels or percentages. Remaining space is divided equally between auto-width items. The implementation is limited to 128 visible items per container. Wrapping, flex grow and shrink factors, ordering and intrinsic sizing are still missing. Oversized rows can overflow.

Open `flex-example.html` with `--file` to see the sample. Use `--snapshot-file flex-example.html PATH.ppm` to render it without opening a window. The same renderer handles both paths.

## Grid

Grid containers support automatic row placement with up to 12 explicit columns and 512 visible items. Column tracks accept pixels, em, rem, percentages, fractions and simple `repeat(n, track)`. Row and column gaps can be set independently. Item alignment supports start, center and end. Row spans, explicit placement, intrinsic sizing, implicit column tracks and subgrid are not implemented.

Open `grid-example.html` with `--file` or use `--snapshot-file grid-example.html PATH.png` to render it. Snapshot paths ending in `.png` use PNG encoding. Other paths use binary PPM.

## Positioning

Relative positioning shifts painted content without changing its place in the document flow. Absolute positioning removes an element from the flow and uses the nearest positioned ancestor for top, left and right offsets. Widths accept pixels or percentages. Offsets accept pixels, em and rem, including negative values.

Bottom offsets are supported for relative positioning only. Fixed and sticky positioning, stacking contexts, z-index and percentage offsets remain unimplemented. Inline containing blocks are approximated. Open `position-example.html` with `--file` to view the sample.

## Tables

HTML tables support rows, header cells and data cells inside optional row groups. Columns currently share the available width equally, with up to 12 columns and 512 rows. Cell padding, borders and backgrounds are painted. Row spans, column spans, intrinsic sizing and border collapse remain unimplemented. Open `table-example.html` with `--file` to view the sample.

The address field accepts search terms. Submitting a search opens DuckDuckGo's HTML search over HTTPS. Search terms are URL-encoded and are limited to 2048 bytes.

## Form controls

Select a text, search or password field to edit it over the page. Enter saves the field and submits the form when a submit button is available. GET and URL-encoded POST forms submit only to the same HTTPS origin. Hidden fields are included. POST redirects cannot replay the body. Passwords are masked, cannot be copied from the field, and are held in memory until leaving the page or submitting. Password forms require POST. There is no password manager. Other control types remain unsupported. Local files cannot submit. Open `form-example.html` with `--file` to try editing.

## Web pages and navigation

Web pages use the full window width with a light background by default. The page renderer supports CSS media sizes and loads HTTPS stylesheets and pictures, including from other hosts. External hosts receive no cookies. Images may be PNG, JPEG, GIF, WebP or SVG. SVG rendering does not load external files.

Use `--snapshot-url HTTPS_URL PATH.png [WIDTH]` to capture a live page. Mouse-wheel scrolling eases toward its target. Page Up, Page Down, Space, arrow keys, Home and End also scroll.

Text and search fields can be edited over the page. Enter saves the field and submits the form if it has a submit button. The address bar remains visible while editing.

Use Ctrl+F to search the current page. Enter advances to the next match. Drag over text to select words, then press Ctrl+C to copy. Ctrl+A selects the page text. Middle-click a link to open it in a new tab.

Use Ctrl+mouse wheel or Ctrl+plus/minus to zoom web pages. Ctrl+0 restores 100%. The supported range is 75% to 200%.

Right-click a link to request a download. Confirm with Enter or cancel with Escape. Files are saved to Downloads without overwriting existing files or opening them. Downloads are limited to 64 MiB.

The shield beside the address field counts distinct blocked advertising and tracking hosts for the current page. Click it to switch protection for that page and reload. The setting lasts for the browser session. The list covers known hosts and cannot block every tracker.

Ctrl+D adds or removes the current HTTPS address from bookmarks. Saved links appear on the home page. Bookmarks are stored in the user's application data directory. HTML documents support UTF-8, UTF-16 with a byte order mark and Windows-1252, including common Latin-1 labels.

## Session cookies

HTTPS responses can set host-only cookies in memory. Cookies are scoped to the exact origin and path and are discarded when the process exits. Domain cookies are rejected. Expires and Max-Age are supported, with Max-Age taking precedence and a 30-day limit. SameSite and persistent storage are not implemented. Cookie values are never written to disk or logs.

Scripts run in a thread of their own while the page loads. They have four seconds, limits for loops and memory, and reach nothing but the page and data from the server of the page. Set `MARDER_LOG=1` to see what they write, and use `--no-scripts` to turn them off.
