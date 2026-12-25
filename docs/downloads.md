# Fast downloads

The browser's normal download remains the default. The optional extension
offers **Fast download** on HTTP(S) links when the native host and its verified
engine are available. Review the address, file name and absolute destination
folder before starting. The download page shows progress and offers pause,
resume and cancel. Reopen an active page from the Tools menu.

The host runs one job at a time, with at most four connections. On Linux a
private runtime lock also prevents concurrent jobs from other browser profiles.
The host uses a private staging directory in the chosen folder and publishes
the finished file without overwriting an existing file. Files are never opened
automatically. The extension is unavailable in private windows, including Bau.

Cookies are off by default. After selecting the cookie option and starting,
the browser requests permission for the destination host and reads cookies for
the link from the source tab's cookie store. Permission is removed after the
read. Cookies are passed to the helper through native messaging and to aria2
through standard input, never through command arguments or a log. The patched
engine sends the header only to the original scheme, host and port. Use
**Download normally** if permission is denied or the helper cannot read cookies.

To recover an interrupted download, reopen the same link, choose the same
destination and file name, and select the resume option. The helper requires
one matching private staging directory and an aria2 control file. It stores a
hash of the address and the file name, not the address or cookies. A server
must support resuming, and the source file must be unchanged. The address hash
does not verify file contents. A crash before a checkpoint can leave an
unrecoverable staging directory. Normal downloads remain available.

## Engine restrictions

The official, unmodified aria2 1.37.0 followed an HTTP redirect to FTP in
the local Windows test. The browser therefore requires a dedicated build
with [the HTTP-only patch](../patches/aria2-http-only.patch). It rejects
non-HTTP(S) redirects, disables server-provided cookies and restricts explicit
cookie headers to the original origin. The patch applies
to the 1.37.0 source blob checked on Windows. It has not yet been compiled
or tested with a patched binary. Do not enable the extension in a release
until the guarded tests pass on MarderLinux.

Install the dedicated executable at `/usr/lib/marder-browser/aria2c`.
On Linux the helper uses `/etc/ssl/cert.pem` for TLS verification and hides
the menu if the bundle is missing. The helper requires Python 3.11 or newer.
After building and testing it, generate
`/usr/lib/marder-browser/aria2-http-only.json` with
`{"profile":"marder-http-only-v2","sha256":"<binary SHA-256>"}`.
Keep both files owned by the package manager and not writable by users.
The manifest checks integrity against the installed package; it does not
prove that a binary was built with the patch. Verify the patch and run
the guarded test before creating the manifest.

## Local checks

From the repository root, with an existing scratch directory:

```sh
node --test tests/download-extension.mjs
python3 -B tests/downloads.py "$aria2" "$work" --guarded
python3 -B tests/download-browser.py "$firefox" "$geckodriver" "$work"
```

The second command checks invalid addresses and names, file contents,
pause/resume, recovery from a saved checkpoint, cancellation, connection count,
FTP redirect rejection and cookie isolation across a port redirect.
The Windows portable upstream build can run the test without `--guarded`
for comparison. Its SHA-256 was checked against the
[Microsoft WinGet manifest](https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/a/aria2/aria2/1.37.0/aria2.aria2.installer.yaml);
the archive came from the [official release](https://github.com/aria2/aria2/releases/tag/release-1.37.0).
The browser check loads the extension temporarily and verifies the expired
request screen and default consent settings. Native messaging and permission
prompts still need testing on MarderLinux.

## Windows measurements, 2026-12-25

The local fixture served about 12 MiB. The baseline was a single Python
HTTP connection, not a browser download. The slow fixture delayed each
connection by 20 ms per 64 KiB. These are elapsed times on this PC.

| Fixture | Single connection | aria2 | Peak connections |
| --- | ---: | ---: | ---: |
| Unthrottled, first run | 0.078 s | 0.172 s | 4 |
| Throttled, first run | 3.969 s | 1.062 s | 4 |
| Unthrottled, later run | 0.031 s | 39.860 s | 4 |
| Throttled, later run | 3.953 s | 1.125 s | 4 |
| Unthrottled, 18:46 UTC run | 0.078 s | 0.547 s | 4 |
| Throttled, 18:46 UTC run | 3.938 s | 1.063 s | 4 |

Unthrottled startup and scheduling varied substantially. These results do
not predict Internet performance. The upstream binary followed the FTP
redirect and forwarded a synthetic cookie across a port redirect. The patched
Linux build must reject the first and omit the cookie on the second.

## Remaining release checks

The extension needs production signing or built-in integration. Register the
native manifest using `python3 downloads/host-manifest.py /absolute/path/host.py`.
Save its output as
`/usr/lib/mozilla/native-messaging-hosts/org.marderbrowser.downloads.json`
in the package, using the installed absolute path to the executable host.
See [Mozilla's manifest locations](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Native_manifests).
Make the host executable. Test the menu, native messaging, missing engine,
restart, slow servers, redirects, file collisions and cleanup on MarderLinux.
Check permission prompts and browser fallback on sites requiring cookies.
Test interruption and recovery on the actual Linux filesystem, including
unchanged and changed source files, missing checkpoints and ambiguous matches.
