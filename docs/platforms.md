# Platform roadmap

MarderLinux comes first. Complete and test all seven milestones there
before starting ports. Platform and store rules were reviewed on 2026-12-24.
Recheck them before choosing a distribution channel or committing funds.

## Shared design

- Maintain desktop ESR settings, source pins, extension license records
  and test pages together. Resolve install locations at packaging time.
- Use the Marder vector artwork, colors and product names as source assets.
  Render icons, launchers and localized UI for each target.
- Keep site grants, action validation and consent rules independent of
  native prompts. Adapt process isolation, credential storage, shutdown
  and profile cleanup to each system. Each AI feature starts off.
- Run the same privacy scenarios on every port. Record actual behavior
  for blocking from first launch, the site switch, login persistence,
  Bau isolation, cancellation and data sent to providers. Track unsupported
  features explicitly.

## Port order

### 1. Windows

Build an installer and a portable distribution. Use separate application
identities and profile locations. Stage the local XPI for the installed
path. For the portable edition, resolve the path after moving the folder
or changing drive letters. Keep update verification and key storage in
the platform layer. Sign, timestamp and verify binaries and the installer
with the publisher's certificate. Test upgrades, removal and moving a
portable copy on a clean machine. [Microsoft SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)

### 2. Debian and Ubuntu

Create versioned .deb packages with declared dependencies, desktop entries
and icons. Test clean installation, upgrades and removal on each target
release. Sign repository metadata and document the per-repository key.
Evaluate Flatpak next, including sandbox restrictions on native helpers,
the keyring, profile directories and local control.
[APT archive authentication](https://manpages.debian.org/stable/apt/apt-secure.8.en.html)
· [Flatpak permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html)

### 3. Android

Use Firefox for Android and GeckoView as the starting point. Verify the
engine maintenance schedule separately. Build native tab, storage, lifecycle
and consent controls. Test uBlock Origin installation and update behavior
against the selected [GeckoView extension APIs](https://mozilla.github.io/geckoview/javadoc/mozilla-central/org/mozilla/geckoview/WebExtensionController.html).
Desktop policy files and the desktop control window require mobile equivalents.

Choose the package ID, signing-key owner and upgrade path before distributing
an APK. Review regional verification rules for direct distribution. Google
Play registration currently costs USD 25 once and requires verification.
[Android signing](https://developer.android.com/studio/publish/app-signing)
· [Developer verification](https://developer.android.com/developer-verification)
· [Play Console](https://support.google.com/googleplay/android-developer/answer/6112435?hl=en)

### 4. iOS

Plan a native WebKit app using WKWebView. Apple's standard review rules
require WebKit. Alternative engines require an entitlement and regional
controls. Apple documents eligibility in the EU from iOS 17.4 or iPadOS 18
and in Japan from iOS 26.2. Evaluate compatibility testing and ongoing
security obligations before considering any regional engine variant.
[Guideline 2.5.6](https://developer.apple.com/app-store/review/guidelines/)
· [EU](https://developer.apple.com/support/alternative-browser-engines/)
· [Japan](https://developer.apple.com/support/alternative-browser-engines-jp/)

Prototype rule lists and nonpersistent storage. Document gaps against
uBlock Origin and Bau before committing to feature coverage. Use Xcode,
test devices and Keychain. Budget for certificates, provisioning and store
review. Standard Apple Developer Program membership currently costs USD 99
per year, subject to local pricing and eligible waivers.
[WebKit content rules](https://developer.apple.com/documentation/webkit/wkcontentruleliststore)
· [Nonpersistent data](https://developer.apple.com/documentation/webkit/wkwebsitedatastore/nonpersistent%28%29)
· [Apple membership](https://developer.apple.com/programs/whats-included/)
