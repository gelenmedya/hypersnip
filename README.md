<img src="assets/hypersnip-256.png" width="96" alt="hypersnip logo">

# hypersnip

A screen snip tool for Windows, written in Rust with GPUI: a [rustyfiles](https://github.com/gelenmedya/rustyfiles) add-on,
installed from rustyfiles' Settings › Add-ons.

**Experimental.** It grows from rustyfiles' built-in snip; pinning, history, text recognition and scrolling capture
are planned. Screen recording is planned as a separate add-on. Please report what goes wrong in the [issues](https://github.com/gelenmedya/hypersnip/issues).

* `hypersnip.exe` opens its Settings window and ends when the window closes. There is no tray icon. With a hotkey set it stays
  running with no window, to hold the hotkey ("Start with Windows" starts it hidden at sign-in, with `--resident`); clear the
  hotkey and it ends once no window is open. A second plain start shows the running one's Settings.
* `hypersnip.exe --snip` takes a snip: it asks the running hypersnip, or does one snip and ends when none runs.
  `--snip --delay 5` waits five seconds first; the Settings window has buttons for 3, 5 and 10.
* Region, window under the pointer (snapping, Tab turns it off), whole screen (F), over every monitor; copy to the clipboard,
  save to a folder as PNG, JPEG or WebP.

* Annotate before copying: after a region (or window, or screen) is chosen it stays editable (handles, drag to move) and a bar
  appears beside it: select, arrow, line, rectangle, ellipse, text, pencil, marker, numbered marker, censor (pixelate / blur / solid),
  spotlight, crop, colour picker; colours, three sizes, undo / redo, copy, save. Keys: A L R O T P M N B H C I S pick a tool,
  Ctrl+Z / Ctrl+Shift+Z, Ctrl+C, Ctrl+S, Enter (copy, or copy and save per the setting), Delete, Shift (straight lines, squares), Esc.
  The picture is drawn at the capture's real pixels. The overlay never takes the foreground, so the keys come from a keyboard hook
  that is on only while annotating (and lets everything through again if the program stops answering). Dead keys and input methods
  do not compose in the text tool.

Settings live in `%APPDATA%\hypersnip\settings.toml` (`HYPERSNIP_CONFIG_DIR` for a test copy; `HYPERSNIP_MULTI_INSTANCE=1`
lets a second copy run beside the first). The hotkey is recorded in Settings by pressing the shortcut, Print Screen included. Licence: MIT.

Credits: the bolt in the logo is Lucide's "zap" (ISC); the interface font is Inal Sans (SIL OFL 1.1, see
`assets/fonts/InalSans-OFL.txt`).
