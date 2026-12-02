# Antigravity CLI

Run `bar install --agy` to set Bar as the user status line. The installer shows
the proposed change and asks before writing to
`~/.gemini/antigravity-cli/settings.json`. If `AGY_CONFIG_DIR` is set, it writes
to `settings.json` in that directory instead. Run `bar install --agy --uninstall`
to restore the status line that Bar replaced or remove Bar's entry.

For a layout specific to Antigravity, save it as `~/.config/bar/agy.conf` or
`$XDG_CONFIG_HOME/bar/agy.conf`. Bar searches its configuration directories for
`agy.conf` first, then falls back to `bar.conf`. Set `BAR_CONFIG` to an absolute
path to use an explicit config file.

See [configuration](config.md) for layouts and placeholders.
