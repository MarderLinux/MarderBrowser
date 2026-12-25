# Marder Browser

The browser of [MarderLinux](https://github.com/MarderLinux), for people and AI agents. It is based on Firefox ESR.

See the [design and release checks](docs/design.md). Development is in progress.
The [normal-mode test guide](docs/normal.md) covers staging and checking
the browser defaults with a signed copy of uBlock Origin.
See [local browser control](docs/mcp.md) for the opt-in MCP server and tests.
The [platform roadmap](docs/platforms.md) starts with MarderLinux.
See the [packaging preparation guide](docs/packaging.md) for the Linux trial.
The [sidebar helper guide](docs/sidebar.md) records its remaining checks.
See [fast downloads](docs/downloads.md) for the guarded aria2 prototype and
its outstanding Linux checks. Normal downloads remain the default.

## What it will do

- Block ads and trackers from the first start, with uBlock Origin.
- Open strict windows, called **Bau**, that make browsers look alike to websites and forget everything when you close them.
- Let AI agents use the browser through MCP, in a profile of their own and only with your permission.
- Offer an AI helper in the sidebar, with the service or local model you choose.
- Offer optional fast downloads when the verified local helper is available.

Everything with AI is optional and off by default.

Firefox is a trademark of the Mozilla Foundation. This project is not connected to Mozilla.

Marder Browser source is licensed under [MPL 2.0](LICENSE).
