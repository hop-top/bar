# Codex status line

Bar can render the footer in the Codex terminal UI through its experimental custom status line feature. The setup below was verified with Codex CLI 0.172.0. Run these commands on the machine running the Codex app server:

```sh
codex mcp add bar -- /absolute/path/to/bar codex
codex features enable tui_extensions_statusline
```

Use an installed bar binary that supports `bar codex`. Restart Codex and start a new conversation so the app server can connect to the provider. Run `/statusline`, open **Choose a status line provider**, and select **Bar**. Codex saves the selection. If you use a remote app server, register the provider there and use an executable path on that host.

Bar uses the usual configuration directories. In each directory it tries `codex.conf` before `bar.conf`. Use `BAR_CONFIG` to select an explicit file, or keep a Codex-specific layout alongside your existing configuration. See [configuration](config.md) for layouts and placeholders.

Codex supplies the active thread's model, reasoning level, working directory, context, and quota data when available. Bar also reads normal repository information and runs configured plugins through its cache. Placeholders that need data Codex does not supply, such as a transcript path, may be empty.

Bar fits the result into one footer row. It preserves supported colors, formatting and HTTP(S) links. Bar click actions (`bar://` links) are unavailable in this footer. Codex polls again one second after a successful read. If a read fails or times out, reselect **Bar** in `/statusline` to restart polling. Press **F2** to inspect any warning. If **Bar** is missing from the picker, check `codex mcp get bar`, the feature flag, and the executable path on the app-server host.

To remove the integration, choose **Default status line** in the provider picker, then run `codex mcp remove bar`.
