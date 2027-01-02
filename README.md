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
* Open the folder after saving: with this on in Settings (off by default), every saved snip and GIF is shown in its folder, selected:
  after Save, Save in the notice, "Save to another folder" and an automatic save. Nothing opens when a snip is only copied, when the
  dialog is cancelled or when saving fails.
* Projects: a name and a folder each, added in Settings. Once there is one, the snip's toolbar has a project button: its list has
  "No project" and every project with its folder, and the one chosen stays active, also after a restart, until you choose
  another. Saved snips and GIFs then go into its folder instead of the save folder (sub folders are made inside it), and "Save to
  another folder" starts there. A project does not turn on saving: a snip that is only copied is still only copied. If the
  project's folder is missing (renamed, or its drive is not connected), hypersnip marks it in the list and in Settings, does not
  make it again and does not save elsewhere: the snip is copied, and a notice names the project and the folder, whatever "After a
  snip" says. Removing a project leaves its folder and files alone.
* Annotate before copying: after a region (or window, or screen) is chosen it stays editable (handles, drag to move) and a bar
  appears beside it: select, arrow, line, rectangle, ellipse, shapes, text, pencil, marker, numbered marker, censor (pixelate / blur / solid),
  spotlight, crop, colour picker, fill; colours, three sizes, undo / redo, copy, save. Keys: X A L R O U T P M N B G E H C I S F pick a tool,
  Ctrl+Z / Ctrl+Shift+Z, Ctrl+C, Ctrl+S, Enter (copy, or copy and save per the setting), Delete, Shift (straight lines, squares), Esc.
  Lines and arrows can be straight, stepped (elbow) or curved, solid, dashed or dotted, with an arrow, an open arrow, a hollow
  triangle, a diamond (filled or hollow), a circle or a bar (T) at either end: the line button at the end of the bar's first row
  opens the choices. They apply to the selected line and to the next ones of that tool, until the snip ends. Drag the small dot in the middle of a
  line to bend it, double-click a bend to remove it; an elbow has its middle segment to drag. A new line stays selected, so it
  can be bent, recoloured and resized at once; press A or L again, or click beside it, before choosing a colour for the next one.
  Double-click a line or arrow to give it a text (Enter ends, Shift+Enter makes a new row); the text follows the line. A strip at
  the selected line's text puts it above, on or below the line (on it, the line leaves a gap; left or right of a steep line),
  left, centred or right along it, turns it with the line, and offers four fonts and four sizes; the choices pass to the next
  lines of that tool. Drag the text to slide it along the line. Empty it to remove it.
  Rectangles can have a solid, dashed or dotted border, rounded corners and a fill: hachure, solid, zigzag, cross-hatch, dots,
  sunburst, dashed or zigzag lines, in the border's colour or one of its own (picking a colour turns on hachure). The rectangle
  button at the end of the bar's first row opens the choices; they apply to the selected rectangle and to the next ones, until the
  snip ends. A new rectangle stays selected like a line, so press R again, or click beside it, before choosing for the next one.
  Drag the dot inside its top-left corner to set any corner radius. A filled rectangle is picked by its inside too, an unfilled one
  by its border or its text. A solid fill at full opacity also stays hidden in a magnifying glass.
  Drag the round handle outside the top side to turn a rectangle (Shift: steps of 15 degrees); its eight handles turn with it, and
  resizing keeps the opposite side or corner in place. The panel also sets the opacity (10 to 100 %), which fades the rectangle as
  one, and moves it to the back, one step back, one step forward or to the front. It steps past the drawings it overlaps, but never
  across a pasted piece, cut, eraser stroke or magnifying glass that overlaps it, nor across a background fill.
  Double-click a rectangle (select or rectangle tool) to type into it, with the same keys as a text. The text wraps inside the
  border and turns with the rectangle; one higher than the box reaches past it. The panel sets its font (Segoe UI, Segoe Print,
  Consolas, Georgia), its size (S, M, L, XL; the bar's three sizes set only the border) and where it stands: left, centre or right,
  top, middle or bottom. It takes the border's colour, black or white on a solid fill of that same colour, and gets a thin edge over
  an open pattern. Markdown and the style buttons work in it when markdown is on in Settings. Emptying it keeps the rectangle.
  Ellipses have the same choices as rectangles (but no corners), can be turned and take text; they keep their own choices, and a
  new one stays selected. A background colour, for rectangles, ellipses and shapes alike, lies under the fill pattern or alone.
  The Shapes tool (U) draws 105 shapes in four groups: Basic (triangles, polygons, plus, frame,
  can and cube), Arrows (27 block and curved arrows), Flowchart (28 symbols) and Call-outs. A click on its button in the bar opens
  the picker, and the button shows the shape the next drag draws (a triangle at first); the key U picks the tool without opening
  it. Choosing another shape leaves the ones already drawn as they are. Shapes have the rectangle's border, fill, colours,
  opacity, layer, turning and text (which stands where PowerPoint puts it, and is never mirrored); only rectangular ones have
  corners to round.
  Call-outs are speech bubbles (rectangle, rounded, oval, cloud), lines with a leader of one to three segments, with a border, an
  accent bar, both or neither, and a folded corner. A new one points to the lower left, or where the snip has room: drag the
  diamond handle at its tip onto what it is about. The tip moves and turns with the box and stays put when the box is resized.
  It is picked by its body, tail, leader or bar, not by the space between. A call-out without a border shows a thin edge while
  you work on it, which is not in the picture.
  To rearrange the picture, drag an area with the cut-out tool (X) and drag it elsewhere, or Ctrl+X / Ctrl+C / Ctrl+V it (a
  selected piece too; Delete empties the area). The eraser (E) brushes over picture and drawings, its size set by the three sizes.
  Both leave the colour around the place, and everything stays inside the snip. The fill tool (F) recolours a background: a click
  fills the connected area, a drag replaces the colour where it started everywhere in the box, so start the drag on the colour to
  replace. A click leaves the insides of letters like "o"; a drag recolours them too. Text keeps its colour; drawings stay on top.
  The arrow keys move the chosen area or piece by a
  pixel (Shift: ten), and while the cut-out tool is on, a loupe beside the pointer shows where exactly the edges go. Before there is
  an area, and while one is being dragged out, the arrow keys move the pointer by a picture pixel.
  A piece (cut out here, or inserted from the buffer) is moved by dragging it and resized by its corners, keeping its shape;
  resizing it down and up again loses nothing. Crop in the strip shows the whole picture faded and
  marks the edges: drag a side or a corner to trim or bring back, or drag inside to slide the picture under the frame; Enter,
  Esc or a click outside ends it. A small strip at the selected piece gives it a border (solid, dashed or dotted,
  in the bar's colour and size), a drop shadow and an opacity of 10 to 100 %. All are off until chosen, and a choice also
  applies to the pieces that follow in this snip.
  The buffer keeps pictures for later snips. Save to buffer (Shift+K) keeps the marked area, else the selected piece, else
  the whole snip, as it looks on screen; Insert from buffer (K) shows the pictures, and a click puts one on the snip, shrunk
  if it would not leave a tenth of the snip free on every side. The last 10 are kept, each can be removed, and nothing is
  stored unless you save it. They are PNG files in `%LOCALAPPDATA%\hypersnip\buffer` on this computer only: screenshots
  stay on disk until removed or pushed out by newer ones. Censored areas are saved censored.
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
  a file (so a chat or a folder takes the animation, not one frame). A GIF that cannot be saved is kept in `%TEMP%\HyperSnip\gif`
  (the last 5 recordings are) and put on the clipboard all the same; the panel says so, and Show shows that copy.

Settings live in `%APPDATA%\hypersnip\settings.toml` (`HYPERSNIP_CONFIG_DIR` for a test copy; `HYPERSNIP_MULTI_INSTANCE=1`
lets a second copy run beside the first). Licence: MIT.

The interface follows the Windows display language, including Russian. `--lang ru` (or `--lang ru-RU`)
selects Russian explicitly, `--lang en` selects English, and `--lang system` follows Windows again.
rustyfiles passes its own language choice when starting the add-on.

Credits: the bolt in the logo is Lucide's "zap" (ISC); the interface font is Inal Sans (SIL OFL 1.1, see
`assets/fonts/InalSans-OFL.txt`).
