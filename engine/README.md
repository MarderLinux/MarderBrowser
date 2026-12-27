# Marder Browser Engine

An experimental browser with an engine of its own, written in Rust: reader for HTML, styles, layout and painting. It uses no web view and no other browser engine. Scripts run in Boa, a finished JavaScript engine. Everything they see of the page is written here.

Do not use it for anything important yet.

## Run

```sh
cargo run -p marder-browser
cargo run -p marder-browser -- https://example.org/
cargo run -p marder-browser -- --file example.html
cargo test --workspace --locked
```

The optional HTTPS download test contacts example.org. Set
`MARDER_DOWNLOAD_TEST_DIR` to an existing project-local build directory and run
`cargo test -p marder-browser browser::tests::live_https_download -- --ignored --exact --test-threads=1`.

On Windows, the password form test creates a temporary certificate in memory
with PowerShell and verifies a local HTTPS POST. It uses synthetic credentials
and a test-only trust store. The normal browser trust store is unchanged.

Linux needs X11 or Xwayland. On Windows, `run-windows.ps1` does the same with a portable toolchain, see [below](#windows).

| Key | What it does |
| --- | --- |
| Ctrl+L | Edit the address, or type words to search with DuckDuckGo |
| Up, Down in the address bar | Select a matching local history address, then press Enter |
| Ctrl+T, Ctrl+W, Ctrl+Tab | Open, close and change tabs |
| Alt+Left, Alt+Right | Back and forward |
| F5, Ctrl+R | Load again |
| Escape | Stop showing a pending page load, or leave the active field |
| Tab, Shift+Tab | Move between links and fields on a web page or the home page. Enter activates a focused link or control |
| Ctrl+F | Search in the page, Enter goes on |
| Ctrl+D | Add or remove a bookmark |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Zoom from 75 % to 200 % |
| Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V | Work in the page and in fields |

A middle click opens a link in a new tab. Right-click a link for options to open
it in a tab, copy its address or download it. Clicking a file link asks whether
to download it. Downloads never replace a file that is already there. The shield next to the address shows how many hosts of advertising and tracking were blocked, a click turns it off for this page.

The home page also has a DuckDuckGo search field. Enter a query and press Enter
or select the search button to open the results.

While a page is loading, the reload button becomes a stop button. Stopping
discards the pending result and prevents further redirects and page scripts
from starting when the request returns. A request already sent may continue
until its timeout, and scripts already running may finish in the background.

Downloads ask for confirmation. The toolbar shows the amount received and offers
pause, resume and cancel. These controls are checked between reads, so a stalled
connection can delay them. Download sockets time out after eight seconds without
a read or write completing. A download has a one-hour deadline, including pauses.
File links use the server's filename when available, including UTF-8 filenames.
Names are cleaned before being shown and checked again before saving.
The completed file is created without replacing an existing file. On file
systems without hard links, the browser copies it to a new file.
An interrupted download is retried once while the browser is running if the
server supplies a length and a strong ETag. The remaining range and ETag must
match. Failed or cancelled downloads are removed. Restarting the browser cannot
resume a download yet.

## What works

- Block, inline, flex, grid, table and floating layout, media queries, variables, gradients and round corners
- JPEG, PNG, WebP, GIF and SVG
- Scripts, with clicks, promises, `fetch` and custom elements
- Forms with GET and POST to the same server, text fields, passwords and check boxes, also for scripts
- Single-choice lists can be opened and selected with the mouse or arrow keys and Enter
- Multiple-choice lists support toggling with the mouse or Space, then confirming with Enter
- Text areas support line breaks and multiline paste. Ctrl+Enter keeps the edit and Escape discards it
- Tabs, history, bookmarks, cookies for the session

## What is missing

- `position: fixed` and `sticky`, animations, video and sound
- Module scripts, workers, canvas and WebGL
- Script events for changed selections
- Limits for the memory of scripts, and a process of their own for them
- Saved cookies and passwords

## Safety

Only HTTPS is loaded, and certificates are always checked. Only HTML can run scripts, everything else is shown as text or offered as a file. Other servers get no cookies, and scripts only read their data if they agree. Scripts stop after 12 seconds. Passwords only go to the scripts of their page and to its server with POST, and they are forgotten when you leave the page.

## Tools

| Option | What it does |
| --- | --- |
| `--snapshot-url URL FILE.png [WIDTH]` | Paints a page into a file |
| `--snapshot-file PAGE.html FILE.png [WIDTH]` | The same for a local file |
| `--snapshot-choice PAGE.html FILE.png` | Paints the first single-choice menu open |
| `--snapshot-textarea PAGE.html FILE.png` | Paints the text area editor open |
| `--snapshot-download FILE.png` | Paints the download confirmation |
| `--check-url URL`, `--check-file PAGE.html` | Load a page without a window |
| `--no-scripts` | Turns scripts off |

`MARDER_LOG=1` shows what scripts write. With a directory instead of `1`, the page they made is also kept there.

## Windows

Unpack `rustc`, `cargo`, `rust-std` and `rust-mingw` of Rust 1.101.0 for `x86_64-pc-windows-gnu` into one directory, and LLVM-MinGW 20261215 (UCRT, x86_64) next to it. Compare the checksums with the ones of the makers. Then:

```powershell
./run-windows.ps1
./run-windows.ps1 -Action test
```
