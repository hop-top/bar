# Codex status line

Codex can display bar in the terminal footer through its experimental status line provider interface.
The setup below was verified with Codex CLI 0.172.0.

## Set up the provider

Run `bar install --codex` on the machine running the Codex app server:

```sh
bar install --codex
```

The installer shows the diff and asks before writing to `~/.codex/config.toml` (or `$CODEX_HOME/config.toml`):

- enables `tui_extensions_statusline = true` under `[features]`
- registers `[mcp_servers.bar]` running `<bar> codex`
- selects `status_line_provider = { server = "bar", tool = "statusline" }` under `[tui]`

Restart Codex to load the status line. You can also switch providers any time in `/statusline` -> **Choose a status line provider**.

## Configure the footer

Use `~/.config/bar/codex.conf` for a Codex-specific layout, or share your existing `bar.conf`.
Bar searches its config directories for `codex.conf` first. Only if that search finds nothing
does it search the same directories for `bar.conf`. An absolute `BAR_CONFIG` path in the
provider environment overrides this search. A minimal layout:

```text
set left "#{model} #{effort} | #{ctx}"
set right ""
```

Each footer read uses the active thread's snapshot. When Codex supplies a workspace directory,
bar uses its absolute path to render repository and plugin segments. Each thread has its own cache.
See [configuration](config.md) for layout syntax and placeholders.

## Limitations

- The footer has one row. Line breaks and tabs become spaces, and long layouts can be clipped.
- Colors, bold, italic, underline and supported HTTP(S) links survive conversion. Custom actions
  such as `bar://` links display their labels only.
- Model, reasoning level, context, tokens and cost depend on the fields Codex supplies.
  Transcript-dependent segments may be empty. Quota segments use account-wide Codex 5-hour and
  7-day windows when the snapshot includes usage and reset times.

## Troubleshooting

- **Bar is missing from the picker.** Run `codex features list` and check that
  `tui_extensions_statusline` is present and enabled. Run `codex mcp get bar` on the app-server
  host. Check the executable path and the `codex` argument, then restart Codex.
- **Running bar codex appears to hang.** The command waits for MCP requests on standard input.
  Open the picker in Codex to use it.
- **Bar is selected but the footer is blank.** Try the minimal layout above and check that the
  thread's workspace directory is accessible. A missing thread ID, empty render, or render that
  exceeds the provider's 750 ms budget can yield an empty footer.
- **Updates stopped.** Press **F2** to inspect any warning. After a failed or timed-out read,
  reselect **Bar** in `/statusline` to restart polling.

## Uninstall

```sh
bar install --codex --uninstall
```

This removes `[mcp_servers.bar]` and bar's `status_line_provider` entry from `~/.codex/config.toml` (leaving unrelated settings and comments intact). If you enabled `tui_extensions_statusline` solely for bar, you can also run `codex features disable tui_extensions_statusline`.
