<img src="assets/hypersnip-256.png" width="96" alt="hypersnip logo">

# hypersnip

A screen snip tool for Windows, written in Rust with GPUI: a [rustyfiles](https://github.com/gelenmedya/rustyfiles) add-on,
installed from rustyfiles' Settings › Add-ons.

**Experimental.** It grows from rustyfiles' built-in snip; pinning, history, text recognition and scrolling capture
are planned. It can already record short GIF clips (described below); longer recordings with sound and video files are planned as a separate add-on. Please report what goes wrong in the [issues](https://github.com/gelenmedya/hypersnip/issues).

* `hypersnip.exe` opens its Settings window and ends when the window closes. There is no tray icon. With a hotkey set it stays
  running with no window, to hold the hotkey ("Start with Windows" starts it hidden at sign-in, with `--resident`); clear the
  hotkey and it ends once no window is open. A second plain start shows the running one's Settings.
* `hypersnip.exe --snip` takes a snip: it asks the running hypersnip, or does one snip and ends when none runs.
  `--snip --delay 5` waits five seconds first; the Settings window has buttons for 3, 5 and 10.
* Region, window under the pointer (snapping, Tab turns it off), whole screen (F), over every monitor; copy to the clipboard,
  save to a folder as PNG, JPEG or WebP. With "Copy snips as files" on (Settings) the clipboard gets the file in that format
  instead of a full-size picture; the last 20 snips are kept for it in `%TEMP%\HyperSnip\snips`.
* Pixel-exact regions: the arrow keys move the pointer by a pixel (Shift: ten), also while you drag, and with "Magnifying glass
  while choosing a region" on (Settings) a loupe beside the pointer shows the pixels around it.
* After a snip: hypersnip's own notice, a Windows notification, or nothing (Settings). A click on the Windows notification opens
  the snip again with the drawing tools, from the popup and from the notification centre: Windows starts the notification
  activator registered for it (`HKCU\Software\Classes\CLSID\{D69668B0-B015-4375-87AF-A75F08D825E3}`, `hypersnip.exe
  --toast-activated`). The last 20 snips are kept for that in `%TEMP%\HyperSnip\snips`.

* Sub folders: Settings can sort saved snips and GIFs into folders inside the save folder by a pattern such as `%y-%mo` or
  `%y\%mon` (date and time, running number, random, computer and user name; an Insert menu lists them). Off by default.
* Annotate before copying: after a region (or window, or screen) is chosen it stays editable (handles, drag to move) and a bar
  appears beside it: select, arrow, line, rectangle, ellipse, text, pencil, marker, numbered marker, censor (pixelate / blur / solid),
  spotlight, crop, colour picker, fill; colours, three sizes, undo / redo, copy, save. Keys: X A L R O T P M N B G E H C I S F pick a tool,
  Ctrl+Z / Ctrl+Shift+Z, Ctrl+C, Ctrl+S, Enter (copy, or copy and save per the setting), Delete, Shift (straight lines, squares), Esc.
  To rearrange the picture, drag an area with the cut-out tool (X) and drag it elsewhere, or Ctrl+X / Ctrl+C / Ctrl+V it (a
  selected piece too; Delete empties the area). The eraser (E) brushes over picture and drawings, its size set by the three sizes.
  Both leave the colour around the place, and everything stays inside the snip. The fill tool (F) recolours a background: a click
  fills the connected area, a drag replaces the colour where it started everywhere in the box, so start the drag on the colour to
  replace. A click leaves the insides of letters like "o"; a drag recolours them too. Text keeps its colour; drawings stay on top.
  The arrow keys move the chosen area or piece by a
  pixel (Shift: ten), and while the cut-out tool is on, a loupe beside the pointer shows where exactly the edges go. Before there is
  an area, and while one is being dragged out, the arrow keys move the pointer by a picture pixel.
  The magnifying glass (G) puts an enlarged disc of what is under it into the picture. For detail work the wheel (or Ctrl+Plus /
  Ctrl+Minus) zooms into the snip, the middle button (or a drag with the select tool) moves the view, Ctrl+0 goes back.
  The picture is drawn at the capture's real pixels. The overlay never takes the foreground, so the keys come from a keyboard hook
  that is on only while annotating (and lets everything through again if the program stops answering).
  Typing a text or a marker's label works like an editor: arrows (Ctrl: by word), Home / End (Ctrl: whole text), Shift to select,
  Ctrl+A, Backspace / Delete (Ctrl: a word), Ctrl+Z / Ctrl+Y, Shift+Enter for a new line, Enter or Esc to finish. A long line
  wraps at the snip's edge. While typing, Ctrl+C, Ctrl+X and Ctrl+V (also Ctrl+Insert, Shift+Insert) copy, cut and paste
  the text's selection as plain text (the Copy button still copies the whole snip); a paste takes up to 10,000 characters.
  The bar's background switch puts a text on a filled box in its colour. A selected text has a grip at its right
  side that sets where its lines wrap. Settings has
  a switch for markdown in texts (off by default): `**bold**` (Ctrl+B), `*italic*` (Ctrl+I), `~~struck~~` (Ctrl+Shift+X),
  `` `code` `` (Ctrl+E), `#`, `##` and `###` headers, `- ` bullets; a backslash keeps a sign as typed. The signs show dimmed
  while typing and go when the text is done, and a small strip of style buttons stands beside the text (marker labels take the
  inline styles only). Accents typed with a dead key work; input methods (Chinese, Japanese and the like) do not.
* Short GIFs: the toolbar's GIF button records the region (or window, or screen) chosen next, for the length beside it (3, 5,
  10, 15 or 30 seconds; a click on it goes to the next, Settings has it too). A small panel beside the region counts the seconds
  and has Stop; it is kept out of the clip. 15 frames a second, the longer side at most 960 px, the pointer drawn in; each frame
  holds only what changed, so a quiet screen makes a small file. The GIF is saved to the snip folder and put on the clipboard as
  a file (so a chat or a folder takes the animation, not one frame).

Settings live in `%APPDATA%\hypersnip\settings.toml` (`HYPERSNIP_CONFIG_DIR` for a test copy; `HYPERSNIP_MULTI_INSTANCE=1`
lets a second copy run beside the first). Licence: MIT.

The interface follows the Windows display language, including Russian. `--lang ru` (or `--lang ru-RU`)
selects Russian explicitly, `--lang en` selects English, and `--lang system` follows Windows again.
rustyfiles passes its own language choice when starting the add-on.

Credits: the bolt in the logo is Lucide's "zap" (ISC); the interface font is Inal Sans (SIL OFL 1.1, see
`assets/fonts/InalSans-OFL.txt`).
