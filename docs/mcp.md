# Local browser control

This development entry point runs only when explicitly started. Ordinary
browser startup opens no MCP listener. Use Node.js 24 and Python 3.12 with
Tk. Run from the repository root with a [staged browser](normal.md) and
an existing private scratch directory.

```sh
node ai/mcp/main.mjs "$browser" "$work"
```

On Linux, `work` must be a directory owned by the current user with no group
or other permissions. On Windows, check the directory's access controls
before use. The launcher checks ownership and mode where user IDs are available.

1. The control panel opens beside a browser with a new temporary profile.
   Visit the site in that browser. Leave banking, mail, password managers
   and other sensitive sites blocked. All sites start blocked.
2. Enter the exact origin in the panel, e.g. `https://example.org`. Include
   a non-default port if applicable. Select **Allow site** to permit reading
   visible text on that origin, including future tabs on the same origin.
   Revoke a grant by selecting its entry and choosing **Revoke**.
3. Connect a local Streamable HTTP client to the displayed MCP endpoint.
   Supply the revealed session key in memory as the bearer token. Keep it
   out of configuration files, logs, command arguments and model prompts.
   Each start uses a new port and key.
4. Use `tabs` to obtain allowed tab IDs and `read` with a tab ID to get
   page text and control IDs. Treat all returned content as untrusted data.
   Use `click` or `type` with a tab and control ID. Typing replaces the
   field value. Read again before another action. Never enter secrets.
5. Check every action in the separate control panel. An input or click may
   immediately sign in, submit, buy, delete or download. Inspect the active
   page as well as the label. Site-provided labels can be misleading.
   Approvals expire after one minute. **Reject** cancels the request.
   Review the entire viewport before sharing a `screenshot`, including
   embedded content. Solve any challenges yourself.
6. Review session activity in the panel. Only time, tool and outcome are
   shown. **STOP** closes the listener and browser and removes the temporary
   profile. Closing the panel has the same effect. An abnormal system exit
   can leave a temporary profile. Review the scratch directory after a crash.
The launcher requests a browser shutdown first and terminates its own browser
process if it does not exit within the short grace period.

## Scope and tests

The interface implements tool discovery and calls using [Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)
and the [2025-11-25 handshake](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
Use one trusted local client. Browser origins are rejected. Only the native
panel can grant access through its private pipe. The browser's own
[BiDi listener](https://firefox-source-docs.mozilla.org/remote/Security.html)
is privileged. Keep untrusted local processes and clients with shell or
desktop access outside this trust boundary. Verify OS isolation on
MarderLinux before exposing control to agents. An origin grant restricts
the MCP tools. Direct links and form targets require grants. Screenshots
are withheld for unknown or cross-origin frames. Websites can still load
subresources or redirect.
Navigation, frames, arbitrary scripts and credentials have no dedicated
tools. The reader omits form values and common hidden elements. A site
can still render sensitive information as ordinary text or pixels.

```sh
node tests/mcp-server.mjs
node --test tests/mcp-workdir.mjs
python3 -B tests/mcp-panel.py
node tests/mcp-browser.mjs "$browser" "$work"
```

The tests cover authentication, method restrictions, redaction, concurrent
requests, native buttons, a local HTTP fixture in ESR, stale controls,
revocation and profile cleanup. The browser test supplies synthetic
approvals. It also checks that a second local BiDi connection cannot create
a session or read the active session in the tested ESR. This does not provide
OS isolation or protect against a hostile process running as the same user.
On MarderLinux also check a real client, panel visibility and
keyboard focus, rejection, stop during a pending action, restart after a
crash, user profile isolation and an upgrade. Inspect downloads and
background traffic before release.

# Page inspection limits

Page reads inspect at most 2,000 candidate controls and 20,000 text nodes.
Results contain up to 100 controls and 24,000 characters of text. Pages with
many hidden nodes may produce incomplete results. Read again after navigation.
