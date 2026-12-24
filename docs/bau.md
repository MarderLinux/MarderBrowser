# Bau session trial

Bau is the strict window design. The development launcher creates a fresh
private profile and cache for every invocation. It enables fingerprinting
resistance and letterboxing and turns off disk caching, form history,
password saving, sync and session recovery. See [Mozilla's limitations on
per-window resistance](https://support.mozilla.org/en-US/kb/resist-fingerprinting)
and [Mullvad Browser settings](https://mullvad.net/en/browser/hard-facts).

On MarderLinux, run the launcher from the repository with a staged browser.
The user's XDG_RUNTIME_DIR must be a private directory owned by the user.

```sh
python3 -B settings/bau.py "$browser"
```

Open each independent session through the launcher. Windows created within
one process can share its profile. The launcher removes its temporary
directory when the process exits, including after a browser process crash.
A terminated launcher can leave files until runtime-directory cleanup.
Downloads the user explicitly saves and external system records have their
own lifetime. The native window action, close behavior with additional
windows and interrupted-session cleanup still need integration testing.

## Reproduce the comparison

Use the [normal test prerequisites](normal.md) and run

```sh
python3 -B tests/bau.py "$firefox" "$geckodriver" "$xpi" "$work"
```

The two test sessions use the same local origin as the normal session.
Check cookies and local storage before and after each restart. The browser
test uses the profile setup function with geckodriver. The standalone
Linux launcher and visible window controls require separate tests.

Open [the comparison page](../tests/fingerprint.html) in normal mode, Bau
and Mullvad Browser on the same MarderLinux device. Use clean profiles,
identical zoom and window dimensions. Resize once, measure again and repeat
after restart. Record versions and boolean results only. Compare the
letterbox margins visually. A zero offset can occur naturally and does
not prove timezone spoofing. Grid alignment depends on window geometry.
Repeat with a public fingerprinting test only after reviewing the data
that site receives. Document mismatches and broken pages.

## Initial results, 2026-12-24

Windows, headless ESR 153.9.0, geckodriver 0.37.1 and uBlock Origin 1.78.2.
Each Bau column used a new profile. Mullvad Browser on MarderLinux is pending.

| Local page observation | Normal | Bau 1 | Bau 2 |
| --- | --- | --- | --- |
| Current UTC offset zero | No | Yes | Yes |
| Two logical processors reported | No | No | No |
| Screen matches viewport | No | Yes | Yes |
| Dimensions on a 100-pixel grid | No | Yes | Yes |

Both Bau sessions began without the earlier cookies or local storage.
Each could store its own test markers. Both blocked the banner fixture,
loaded the control image and removed their profile directories on exit.
Normal mode retained its own markers and measurements. The two-processor
check failed in both strict sessions. The driver also disables password
saving in its normal test profile, so that comparison is inconclusive.
