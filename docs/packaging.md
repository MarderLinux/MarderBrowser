# MarderLinux packaging

This is the preparation guide for the MarderLinux package maintainer.
No release package has been built or verified on MarderLinux yet. The package
recipe belongs to the distribution. Keep the browser repository and distribution
recipe separate.

## Inputs

- Pin the Firefox ESR release and exact source revision. Verify the official
  source and artifact downloads using their published checksums or signatures.
- Record the Marder Browser commit, branding inputs, configuration and any
  patches. Pin the signed uBlock Origin XPI from [normal mode](normal.md).
- Use Mozilla's [Linux build prerequisites](https://firefox-source-docs.mozilla.org/setup/linux_build.html)
  and [artifact build instructions](https://firefox-source-docs.mozilla.org/contributing/build/artifact_builds.html).
  Check that artifacts exist for the exact revision and architecture. Obtain
  any missing build dependencies through the approved distribution process.
- Measure free space before downloads. Keep the project reserve and the
  approved download limit. Run with low priority and at most two CPU threads.
  A full source build requires separate approval.

## Artifact trial

Use an ordinary user and a clean, disposable ESR checkout. The following
variables are absolute paths on the build host. `repo` is this repository,
`source_dir` the checkout, `firefox` a verified upstream executable and
`work` a private scratch directory. Select two CPUs available to the user
for `cpu_set`.

```sh
export MOZCONFIG="$repo/branding/mozconfig"
taskset -c "$cpu_set" nice -n 19 node "$repo/branding/stage.mjs" "$source_dir" "$firefox" "$work"
cd "$source_dir"
taskset -c "$cpu_set" nice -n 19 ./mach build -j2
taskset -c "$cpu_set" nice -n 19 ./mach package
```

The branding generator requires a fresh `browser/branding/marder` directory.
The artifact trial validates resources and UI only. It cannot deliver changes
to native code. Stop if artifacts do not match. Do not silently fall back to
a full build. Record elapsed time, peak memory, disk usage and build logs.

## Package staging

Unpack the trial package into a clean package staging root. Set `runtime` to
the directory in that root which will contain the browser executable.
For the intended installation prefix `/usr/lib/marder-browser`, run

```sh
python3 -B "$repo/settings/stage.py" "$runtime" "$xpi"
```

The script checks the XPI hash, ID and version and refuses to overwrite
existing files. Its policy uses the installed absolute path. For a disposable
test tree, supply `--prefix "$runtime"` instead. Keep the XPI in
`distribution/extensions/` and the policy in `distribution/`. Review
[normal mode](normal.md) and [Bau](bau.md) before testing.
Check the staging operation without installing anything with
`python3 -B tests/stage.py "$xpi" "$work"` from the repository root.
Install the Bau launcher and its adjacent preferences only after verifying
the distribution's launcher paths. Keep user profiles out of the package.
The [Bau toolbar prototype](bau.md) also needs its native host, browser path
configuration and a signed or built-in extension. Verify registration and
independent window cleanup before enabling it in a release.

The [sidebar helper](sidebar.md) is a development extension. Its native
keyring bridge needs Python 3 and Secret Service. Generate the native host
manifest as documented there. The extension's production signing or built-in
integration and its opt-in UI still need verification. Do not disable add-on
signature checks to install it. Do not enable AI or configure a provider in
the package. The MCP service must also remain off until explicitly started.

## Optional fast downloads

Build a dedicated aria2 1.37.0 executable with
`patches/aria2-http-only.patch` applied. Keep it separate from the system
aria2 package. The existing `/usr/bin/aria2c` is useful for a baseline test,
but its OpenSSL build alone does not restrict redirects or cookie headers.
The upstream Windows test followed an FTP redirect and forwarded a synthetic
cookie across ports. Apply the patch to the matching source and build the
dedicated executable with OpenSSL. Install it as
`/usr/lib/marder-browser/aria2c`. The helper requires the readable system
certificate bundle `/etc/ssl/cert.pem` and Python 3.11 or newer.

Run `python3 -B tests/downloads.py "$aria2" "$work" --guarded` against the
patched executable on MarderLinux. Check TLS with a trusted and an untrusted
certificate, and check that the native host refuses a missing or changed
binary and a missing CA bundle. Create the v2 hash manifest only after these
checks pass. Retain the GPL notices and provide the matching source,
patch and build information. Follow [downloads](downloads.md) for the guarded
tests, executable hash manifest and native host registration.

Do not install the extension or enable its menu until the patched binary
passes the Linux tests. The browser uses normal downloads by default.
The extension still needs production signing or built-in integration.

Include desktop entry and icon resources under the Marder name. Verify the
executable name and installed paths against the actual artifact. Retain
third-party notices and provide matching source, including uBlock Origin
source and build information, as described in [design](design.md).

Check the executable and application metadata in the unpacked package before
release. Supply the actual installed executable file name:

```sh
python3 -B "$repo/settings/check-identity.py" "$runtime" marder-browser
```

This check requires a Marder application and remoting identity. Resolve any
failures in the build configuration or packaging before shipping. Run the
synthetic checks with `python3 -B tests/package-identity.py`. These checks do
not replace testing the built browser's name, profile separation and desktop
integration on MarderLinux.

## Release checks

1. Run the normal, Bau, sidebar and MCP checks on MarderLinux. Test offline
   first launch, ad blocking, per-site exceptions, login persistence and
   search. Inspect policy errors and network traffic.
2. Check names and logos in all shipped locales and themes. Test separate
   Bau windows, cleanup after closing and crashes, and normal-profile
   isolation. Compare with Mullvad on the same host and record failures.
3. Test sidebar permissions, the real keyring and MCP approvals with a
   disposable profile. Verify AI is off on first launch.
4. Test an upgrade from the previous package and confirm profile retention.
   Verify distribution-managed security updates before disabling upstream
   application updates. Do not ship a stale ESR.
5. Have the distribution maintainer sign the package and repository metadata
   after the user resolves the signing question. Publish matching source and
   notices with the binary.
6. Verify optional fast downloads and the HTTP-only engine on MarderLinux.
   Check pause/resume, cancellation, redirects, file collisions, normal
   fallback and absence in Bau. See [downloads](downloads.md).
