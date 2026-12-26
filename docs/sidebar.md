# Sidebar helper

The development WebExtension in `ai/sidebar` provides summarization, questions
and translation. It has no default provider and sends nothing until the user
reviews the complete request and selects Send. The source and response are
rendered as text. Web content is untrusted.
Page capture excludes hidden elements and form controls and limits the text
to 40,000 characters and 20,000 text nodes. Large pages may be incomplete.
Review the request for sensitive information before sending.

Enter a complete OpenAI-compatible chat completions URL and model in settings.
Use **Manage services** in the sidebar to add or remove a service at any time.
HTTPS and loopback HTTP services are supported. An optional key is stored
through the Linux Secret Service bridge. It is never stored in extension
storage or included in the request preview. Do not put keys in URLs.

The bridge requires Python 3, `/usr/bin/secret-tool` and an unlocked Secret
Service session. Package `keyring.py` as an executable and register a Firefox
native messaging manifest named `org.marderbrowser.keyring` with its absolute
installed path, type `stdio` and `allowed_extensions` containing only
`helper@marderbrowser.org`. Registration and real keyring tests remain pending.
Keyless providers do not require the bridge.

Generate the manifest on the packaging host with
`python3 ai/sidebar/host-manifest.py /absolute/installed/path/keyring.py`.
The package should place its output at
`/usr/lib/mozilla/native-messaging-hosts/org.marderbrowser.keyring.json`
if that is the directory searched by the packaged browser. Verify this with
the MarderLinux build before shipping.

Firefox host permissions cover a scheme and hostname across ports. The browser
permission prompt therefore covers more than one port. The helper checks the
selected page's full origin and the exact configured endpoint separately.
Permissions are requested on user interaction. Removing a page also requests
removal of its host permission. Switching tabs, navigating away or failing
to read a page clears the captured text and releases its permission.
Provider permissions are released after a request, a discarded preview or
a failed preview. If the provider and page share a host permission, it stays
until the page is cleared. Firefox may revoke the same host permission for
other sidebar windows as well, so those windows check it again before sending.

The helper is not yet bundled in the browser. Native sidebar integration,
automatic installation and Linux verification remain pending. The development
extension must be explicitly loaded for manual testing.

Run `node --test tests/sidebar.mjs tests/sidebar-capture.mjs tests/sidebar-permissions.mjs`
with Node.js 24 to check preview, permission cleanup, all three
tasks, single use, cancellation and redirect rejection against a loopback
fixture. Run `python tests/sidebar-browser.py FIREFOX GECKODRIVER WORK` to
check temporary installation and settings in a disposable browser profile.
The latter requires a writable work directory and a working local browser
automation environment. It does not exercise interactive permission prompts.
Run `python tests/sidebar-keyring.py` for bridge tests with a simulated
keyring client. These tests do not access the system keyring.
The interface selects German for German browser locales and English otherwise.
Run `node --test tests/sidebar-strings.mjs` to check language selection and
error redaction.
