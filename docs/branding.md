# Marder branding and artifact trial

Use the Marder line drawing in [marder.svg](../branding/marder.svg). Its
rounded dark background preserves contrast in light launchers. Icons of
32 pixels or less have heavier lines. Check the wordmark in both themes.

## Prepare a disposable source tree

Use a verified ESR checkout matching the target revision. The reviewed
[ESR tree](https://github.com/mozilla-firefox/firefox/tree/FIREFOX_153_9_0esr_RELEASE/browser/branding/unofficial)
provides the build files and jar manifests. The generator copies those files
with their notices, writes the Marder strings and generates icons with a
clean upstream ESR renderer. The renderer uses Node.js 24 and a temporary
headless profile. It starts no MCP service.

Set `source_dir` to the ESR checkout, `firefox` to the upstream executable
and `work` to an existing scratch directory. From this repository run

```sh
node branding/stage.mjs "$source_dir" "$firefox" "$work"
node tests/branding.mjs "$source_dir/browser/branding/marder"
```

The target `browser/branding/marder` must be new. Check the generated
files against the manifest and inspect `default16.png`, `default32.png`,
`default128.png` and `content/about-logo@2x.png`. On an ESR update check
new manifest entries and changed locale keys before building.

## MarderLinux only

Start in this repository. Use a configured Linux build environment and the
[artifact instructions](https://firefox-source-docs.mozilla.org/contributing/build/artifact_builds.html).
Verify matching prebuilt objects are available, budget for downloads and
keep the disk reserve. Run as an ordinary user at low priority.

```sh
export MOZCONFIG="$PWD/branding/mozconfig"
cd "$source_dir"
nice -n 19 ./mach build -j2
nice -n 19 ./mach run -no-remote -profile "$fresh_profile"
```

Use a new empty directory for `fresh_profile`. Inspect the launcher,
window title, About dialog, private window, new tab, settings, profile
path and application metadata. Check all shipped locales and both themes.
Review upstream strings outside branding, including fallback resources.
Check the binary identity and profile isolation again after a source build.
Keep the trial internal. The [normal-mode files](normal.md) need staging
in the browser directory before package tests.

The local start page contains only the Marder name and symbol. New tabs stay
blank. The staging script copies the page and its SVG into the distribution
directory. It does not contact a remote service.

Install `branding/marder-browser.desktop` in the desktop applications directory
and `branding/marder.svg` as the scalable `marder-browser` application icon.
Provide the `marder-browser` executable on PATH. The build configuration sets
the remoting name explicitly to keep desktop activation separate from Firefox.
Check the actual window
class, taskbar icon, About dialog and desktop launch on MarderLinux before
setting a matching StartupWMClass in the desktop entry if needed.
