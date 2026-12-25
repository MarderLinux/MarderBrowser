# Normal mode

Use a clean copy of ESR 153 for testing. The normal profile keeps first-party
login cookies. New tabs start blank. The local home page displays the
Marder name and symbol without network requests. DuckDuckGo handles
searches. Tracking protection and the uBlock Origin toolbar button are on.
To allow a site in uBlock Origin, open the button, select power and reload.
Check the browser shield separately if tracking protection affects the site.
The signed uBlock XPI is bundled in `distribution/extensions/`. Firefox
installs it into each new profile. Users can disable or remove it in the
extension manager. Firefox records the initial installation in the profile
and does not reinstall a removed distribution add-on. Test upgrades after
removal before release. See [Mozilla's distribution documentation](https://firefox-source-docs.mozilla.org/browser/DistributionIni.html).

## Stage the files

Use Python 3.12 and the signed [1.78.2 XPI](https://addons.mozilla.org/firefox/downloads/file/5456990/ublock_origin-1.78.2.xpi).
The staging script checks the SHA-256 from the [Mozilla API](https://addons.mozilla.org/api/v5/addons/addon/ublock-origin/),
extension ID and version before writing. Run from the repository root.

```sh
python3 -B settings/stage.py "$package_root/usr/lib/marder-browser" "$xpi"
```

The packaged runtime path is `/usr/lib/marder-browser`. For a disposable
local copy, pass the absolute directory containing the executable as both
the first argument and `--prefix`. Keep that directory in place while
running the browser. Always start with a clean staging tree. Keep upstream
signature checks and add-on updates enabled. Review [source and license
requirements](design.md) before distributing any files. On upgrade, refresh
the version, hash, download link and source together and test an existing profile.
Distribution add-on upgrades normally follow an application version change.

## Browser check

Use an upstream ESR binary in its own directory, geckodriver 0.37.1,
the XPI above and a scratch directory with room for an extra browser copy.

```sh
python3 -B tests/normal.py "$firefox" "$geckodriver" "$xpi" "$work"
```

The test grants system access to its local test driver to read browser
settings. It uses a fresh profile, a temporary browser copy and a loopback
fixture. External HTTP(S) uses a closed proxy port. It checks active uBlock
Origin, a blocked banner request, a control request, privacy defaults,
search and persistence of a synthetic cookie across restart.
The test enables `extensions.installDistroAddons` because WebDriver disables
distribution add-ons by default. It checks disabling across a restart,
re-enabling, removal and another restart.

On MarderLinux also check a disconnected first launch, toolbar placement,
the per-site switch and reload, a real login on a test account, policy errors
in `about:policies`, search defaults in each locale, and background traffic.
Repeat the tests after a package upgrade. Inspect the first page loaded
immediately at startup for any requests before extension activation.
