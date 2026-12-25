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

The current prototype does not forward browser cookies. Use **Download normally**
for authenticated downloads or when aria2 fails. This avoids forwarding a
cookie header to a redirect target. Normal downloads use the browser's own
cookie handling. Fast downloads cannot currently be recovered from the UI
after a browser restart. These limitations need resolution before release.

## Engine restrictions

The official, unmodified aria2 1.37.0 followed an HTTP redirect to FTP in
the local Windows test. The browser therefore requires a dedicated build
with [the HTTP-only patch](../patches/aria2-http-only.patch). It rejects
non-HTTP(S) redirects and disables server-provided cookies. The patch applies
to the 1.37.0 source blob checked on Windows. It has not yet been compiled
or tested with a patched binary. Do not enable the extension in a release
until the guarded tests pass on MarderLinux.

Install the dedicated executable at `/usr/lib/marder-browser/aria2c`.
After building and testing it, generate
`/usr/lib/marder-browser/aria2-http-only.json` with
`{"profile":"marder-http-only-v1","sha256":"<binary SHA-256>"}`.
Keep both files owned by the package manager and not writable by users.
The manifest checks integrity against the installed package; it does not
prove that a binary was built with the patch. Verify the patch and run
the guarded test before creating the manifest.

## Local checks

From the repository root, with an existing scratch directory:

```sh
node --test tests/download-extension.mjs
python3 -B tests/downloads.py "$aria2" "$work" --guarded
```

The second command checks invalid addresses and names, file contents,
pause/resume, cancellation, connection count and FTP redirect rejection.
The Windows portable upstream build can run the test without `--guarded`
for comparison. Its SHA-256 was checked against the
[Microsoft WinGet manifest](https://raw.githubusercontent.com/microsoft/winget-pkgs/master/manifests/a/aria2/aria2/1.37.0/aria2.aria2.installer.yaml);
the archive came from the [official release](https://github.com/aria2/aria2/releases/tag/release-1.37.0).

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

Unthrottled startup and scheduling varied substantially. These results do
not predict Internet performance. The upstream binary followed the FTP
redirect; the patched Linux build must reject it.

## Remaining release checks

The extension needs production signing or built-in integration. Register the
native manifest using `python3 downloads/host-manifest.py /absolute/path/host.py`.
Make the host executable. Test the menu, native messaging, missing engine,
restart, slow servers, redirects, file collisions and cleanup on MarderLinux.
Check the browser fallback on sites requiring cookies and document the
remaining authenticated fast-download and restart-recovery work.
