# Sidebar helper

The development WebExtension in `ai/sidebar` provides summarization, questions
and translation. It has no default provider and sends nothing until the user
reviews the complete request and selects Send. The source and response are
rendered as text. Web content is untrusted.

Enter a complete OpenAI-compatible chat completions URL and model in settings.
The current implementation supports keyless HTTPS and loopback HTTP services.
Credentials and the system keyring adapter remain pending. Do not put keys in
URLs or extension storage.

Firefox host permissions cover a scheme and hostname across ports. The browser
permission prompt therefore covers more than one port. The helper checks the
selected page's full origin and the exact configured endpoint separately.
Permissions are requested on user interaction. Removing a page also requests
removal of its host permission.

The helper is not yet bundled in the browser. Native sidebar integration,
automatic installation and Linux verification remain pending. The development
extension must be explicitly loaded for manual testing.

Run `node --test tests/sidebar.mjs tests/sidebar-capture.mjs` with Node.js 24 to check preview, all three
tasks, single use, cancellation and redirect rejection against a loopback
fixture. Run `python tests/sidebar-browser.py FIREFOX GECKODRIVER WORK` to
check temporary installation and settings in a disposable browser profile.
The latter requires a writable work directory and a working local browser
automation environment. It does not exercise interactive permission prompts.
