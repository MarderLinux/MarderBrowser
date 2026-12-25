# Marder Browser design

First target: MarderLinux. Review date: 2026-12-25. Windows currently
runs upstream smoke tests. See the [platform roadmap](platforms.md)
for later ports. This document describes the intended product and release checks.

## Base and maintenance

Use Gecko from **153.9.0esr**. Check [Mozilla product details](https://product-details.mozilla.org/1.0/firefox_versions.json)
and [enterprise notes](https://firefox-admin-docs.mozilla.org/release-notes/)
before each package. The [release calendar](https://whattrainisitnow.com/calendar/)
lists 153.10 for 2027-01-12, 175.0 ESR for 2027-06-29 and 153.27
for 2027-09-07, the last 153 update shown at review time. Plan to switch
during the overlap. Recheck the [ESR cycle](https://support.mozilla.org/en-US/kb/firefox-esr-release-cycle)
as dates can move. Track point releases between scheduled updates.

On 2026-12-25 the [Mozilla version feed](https://product-details.mozilla.org/1.0/firefox_versions.json)
still listed 153.9.0esr. The [Mozilla Add-ons API](https://addons.mozilla.org/api/v5/addons/addon/ublock-origin/)
still listed uBlock Origin 1.78.2 with the pinned SHA-256. Recheck before release.

Keep the exact source revision, checksums, configuration, patches and
extension version for each build. Reapply small patches, run the checks below
and deliver security fixes via MarderLinux packages. Hold releases on a stale
base or a failed update test.

## Distribution

- Marder source and changes to covered Firefox files use [MPL 2.0](../LICENSE).
  Retain notices and third-party licenses, including about:license. Publish
  the matching covered source alongside each binary and tell recipients
  where to get it. Preserve recipients' source rights.
  [MPL sections 3.1–3.4](https://www.mozilla.org/en-US/MPL/2.0/)
- Keep [uBlock Origin](https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/)
  as a separate signed XPI. Check its ID, hash, version and license at every
  update. For the reviewed 1.78.2 release, include GPL-3.0-only and notices.
  Offer the complete corresponding source, build scripts and any changes at
  no extra cost alongside the package. Check each bundled list's terms.
  [GPL sections 4–6](https://github.com/gorhill/uBlock/blob/master/LICENSE.txt)
  · [Filter licenses](https://github.com/gorhill/uBlock/wiki/Filter-list-licenses)
- Use [Mullvad Browser](https://github.com/mullvad/mullvad-browser#license)
  and [Tor Browser](https://support.torproject.org/about-tor/using-and-sharing/distributing/)
  as behavioral references. Reused MPL files require matching source and
  notices. Review individual files and dependencies before reuse. A Tor bundle
  also requires the Tor software's license file and compliance with each
  component's license, including GPL source obligations for NoScript.
- Use Marder Browser and original Marder artwork across the executable,
  launcher, window, help pages, icons and package. Modified defaults and
  bundled extensions affect Mozilla branding permission. Reserve upstream
  names for factual references and required notices. Audit localized strings
  and fallback images before release.
  [Mozilla](https://www.mozilla.org/en-US/foundation/trademarks/distribution-policy/)
  · [Tor](https://www.torproject.org/about/trademark/)
  · [Mullvad](https://mullvad.net/en/press)
  · [Brave](https://brave.com/terms-of-use/)

## External services

Link to the public [add-on catalog](https://addons.mozilla.org/en-US/about)
and use its [documented API](https://mozilla.github.io/addons-server/topics/api/addons.html)
to check versions and digests. Check redistribution rights per add-on.
Keep signature verification enabled. Bundle the verified XPI locally so
startup works offline. Review catalog integration, extension updates, blocklists
and other background services separately before shipping.

[Mozilla's service terms](https://www.mozilla.org/en-US/about/legal/firefox/)
cover the accompanying browser. A fork needs its own basis for service access.
Exclude upstream credentials. Resolve phishing and malware protection before
release and disclose coverage. Direct [Google Safe Browsing](https://developers.google.com/safe-browsing/terms)
requires independent setup, noncommercial use unless separately agreed,
accurate attribution, user notices and fresh data within 30 minutes for warnings.
Check actual network destinations in a clean packaged profile.

## Profiles and controls

- Normal keeps logins. Show the local Marder home page and blank new tabs,
  search with DuckDuckGo, disable sponsored
  content and telemetry, enable tracking protection and provide uBlock Origin's
  site switch. Check the first offline launch, blocking on a local fixture,
  site exceptions and cookie persistence after restart.
- Bau starts a new process with a private temporary profile for each window.
  [Fingerprinting resistance](https://support.mozilla.org/en-US/kb/resist-fingerprinting)
  can affect ordinary windows even with the private-only preference.
  [Private windows](https://support.mozilla.org/en-US/kb/common-myths-about-private-browsing)
  also share session lifetime. Isolate cache, disable recovery and sync, and
  clean owned data on close and after crashes. Test simultaneous windows,
  normal-profile integrity and cleanup. Compare fingerprint results against
  Mullvad Browser on the same host and publish differences and breakage.
  Downloads deliberately saved outside the profile need explicit handling.
- Automation, its separate empty profile and the sidebar are opt-in. Test
  ordinary browsing with all three disabled. Use [WebDriver BiDi](https://www.w3.org/TR/webdriver-bidi/)
  for tab discovery, text, screenshots and interaction. The
  [remote agent](https://firefox-source-docs.mozilla.org/remote/Security.html)
  is privileged. Isolate it from clients. Expose a limited local MCP interface
  with a fresh session secret, exact site grants and sensitive sites denied
  initially. Treat page data as untrusted. Keep stop and approval controls
  outside page and agent reach. Confirm purchases, submissions, deletion,
  downloads and sign-in before acting. Test navigation races, rejection,
  stop, redaction and secret isolation. Preserve automation indicators and
  CAPTCHA challenges.
- The sidebar previews the recipient and exact outgoing content for each
  summary, question or translation. Support explicitly configured local or
  OpenAI-compatible endpoints first. Keep keys in the OS keyring. Exercise
  consent, cancellation and errors with a local mock.

## Build and verification

[Mozilla's Linux minimum](https://firefox-source-docs.mozilla.org/setup/linux_build.html)
is 30 GB free and 4 GB RAM, with 8 GB or more recommended. Setup alone can
take one to two hours. Allow several hours for a full two-thread build as
a planning estimate. Measure elapsed time, memory and disk on MarderLinux.
Keep the workstation's 30 GB reserve separate from build space.

Try a matching [artifact build](https://firefox-source-docs.mozilla.org/contributing/build/artifact_builds.html)
first with `ac_add_options --enable-artifact-builds` and `./mach build -j2`.
Verify availability for the exact ESR revision. This covers UI resources
and scripts. Native changes and production binaries need a separately
approved source build. Check branding, policies, signatures, startup with
network disconnected, profile separation and upgrade from the previous
package on MarderLinux before distribution.
