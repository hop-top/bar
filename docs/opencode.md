# OpenCode

OpenCode v2 displays custom status lines through its TUI plugin system rather than a shell-command `statusLine` setting. The setup below targets OpenCode v2.4+.

## Install

Run `bar install --opencode` to install the TUI plugin bridge and register it in `~/.config/opencode/cli.json`:

```sh
bar install --opencode
```

The installer shows the diff and asks before writing:

- `~/.config/opencode/plugins/bar.tsx` — thin OpenCode v2 TUI plugin that collects the active session's state, pipes JSON (`{"product":"opencode",...}`) to `bar render`, and renders the styled ANSI output in the `app` slot at the bottom of the terminal.
- `~/.config/opencode/cli.json` — adds the plugin path to the `plugins` array, keeping all existing keys and plugins.

If `OPENCODE_CONFIG_DIR` is set (or `XDG_CONFIG_HOME` is set), the installer targets `cli.json` and `plugins/bar.tsx` in that directory instead. Restart OpenCode (or reload plugins) after installing.

### Plugin options

To override the `bar` binary path, target slot, or refresh interval, replace the string entry in `cli.json` with an object entry:

```json
{
  "plugins": [
    {
      "package": "/Users/you/.config/opencode/plugins/bar.tsx",
      "options": {
        "bar": "/Users/you/.local/bin/bar",
        "surface": "app",
        "refreshMs": 5000
      }
    }
  ]
}
```

The `BAR_BIN` environment variable also overrides the binary path.

## Configure the layout

For an OpenCode-specific layout, save it as `~/.config/bar/opencode.conf` or `$XDG_CONFIG_HOME/bar/opencode.conf`. Bar searches its configuration directories for `opencode.conf` first, then falls back to `bar.conf`. Set `BAR_CONFIG` to an absolute path to use an explicit config file.

A minimal layout:

```text
set left   "#{model}#{effort} │ #{ctx} │ #{repo}:#{branch}"
set center "#{agents} │ #{cost} │ #{duration}"
set right  "#{account}"
```

See [configuration](config.md) for layouts and placeholders.

## Behavior and limitations

- `model`, `effort` (OpenCode's model `variant`), `ctx`, `tokens`, `cost`, `duration`, `agents` (running child sessions), `name` (session title), `version`, and repository/plugin segments all populate from OpenCode's live TUI state.
- ANSI 16-color, 256-color, truecolor RGB, bold, dim, italic, underline, and OSC 8 hyperlinks translate to `@opentui/solid` spans.
- Transcript-dependent placeholders (such as `ttft`, `tps`, `misses`, `compactions`) stay empty unless a transcript file is supplied.
- When `account` is used without an account email, `OPENCODE_API_KEY` is checked instead of Claude's credentials.

## Uninstall

```sh
bar install --opencode --uninstall
```

This removes the `bar.tsx` entry from `cli.json` and deletes `plugins/bar.tsx`.
