# Sidebar request preview

The [request module](../ai/sidebar/request.mjs) is a development component.
It stays inactive until called. The native sidebar and system keyring
connection are pending.

Pass an explicit endpoint, model, task and selected page text to `preview`.
The tasks are `summarize`, `question` and `translate`. For the latter two
set `prompt` to the question or target language. Use the complete
[chat completions endpoint](https://docs.ollama.com/api/openai-compatibility)
of a local or HTTPS provider. The module currently supports keyless
endpoints. Never put credentials in the URL.

Show the returned `url` and complete `body` as plain text in the browser
panel. When the source page, selection or options change, call `cancel()`
and discard the preview. Require an explicit user click before calling
`send()`. Each preview allows one attempt. Render the reply as text.
Keep credentials in a separate native keyring adapter scoped to an approved
provider. The page and the model have no approval controls.

Run `node tests/sidebar.mjs` with Node.js 24. A loopback test provider
checks the exact body, all three tasks, no requests during preview, reuse
rejection, redirects and cancellation. The tests use synthetic content.
User interaction and real providers still need separate checks.
