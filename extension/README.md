# OpenPly browser extension

Sends a finished Chess.com or Lichess game to OpenPly on the same computer, shows whether OpenPly
already has it or has reviewed it, and opens it there. One folder serves Firefox (140 or newer) and
Chrome, Edge, Brave and Chromium (120 or newer). There is no build step and no dependency.

## Load it

The extension is not in a store yet.

* **Chrome, Edge, Brave, Chromium:** open the extensions page (`chrome://extensions`), turn on
  *Developer mode*, choose *Load unpacked*, and pick this folder. The `key` in the manifest keeps
  the ID at `bgoidknfdhghjoalddjpgemgnloibjde`, which OpenPly allows.
* **Firefox:** open `about:debugging#/runtime/this-firefox`, choose *Load Temporary Add-on*, and
  pick `manifest.json`. Firefox removes it when it closes; a lasting install needs a signed copy
  (see [docs/ply-link-publishing.md](../docs/ply-link-publishing.md)).

Then, in OpenPly, open **Settings → Ply Link** and press **Install** for that browser. Open a
finished game and click the OpenPly button in the toolbar.

If it does not connect, press **Check connection** in the same place. It starts OpenPly the way the
browser does and says what went wrong and how to fix it.

## What it may do

| Permission | Why |
| --- | --- |
| `activeTab` | the address of the tab you click the button on, and nothing before the click |
| `scripting` | ask that site, from that tab, for the record of that one game |
| `nativeMessaging` | talk to OpenPly on this computer |

It asks for no site access, has no background page and no content script, loads no remote code, and
has no analytics. It sends nothing anywhere except to OpenPly on this computer.

## Games in progress

The extension never reads the board or the moves on the page. It first asks the site only whether
the game is over:

* **Lichess:** the game's headers, requested without moves. Without a final result it stops there.
* **Chess.com:** the site's own game record. That answer can contain the moves of a running game, so
  only its "finished" and result fields are looked at, inside the page. If the game is not over, the
  rest is thrown away there and never reaches the extension or OpenPly.

OpenPly is not told that the page shows a running game, and it refuses any game without a final
result on its own. Chess.com does not document this record, so the site can change it at any time.
The extension then says it could not read the game, and the game can still be imported in OpenPly.

## Files

| File | Contents |
| --- | --- |
| `games.js` | which game a tab shows, asking the site for it, decoding it |
| `link.js` | the native-messaging conversation ([spec/link](../spec/link/README.md)) |
| `popup.html`, `popup.css`, `popup.js` | the popup |
| `_locales/` | English, Spanish and German text; the browser picks one |
| `tools/package.mjs` | writes the folders a store takes to `target/extension/` |

## Test

```
node --test extension/tests/*.test.mjs
```

End to end, with a real browser, the real host and a temporary archive, against a fake Chess.com and
Lichess (nothing reaches the real sites; needs Node 24, `openssl`, and the UI's `npm ci`):

```
cargo build -p openply-link
OPENPLY_CHROMIUM=/path/to/chromium node extension/e2e/run.mjs chromium
GECKODRIVER=/path/to/geckodriver FIREFOX=/path/to/firefox node extension/e2e/run.mjs firefox
```

`OPENPLY_HOST=target/debug/openply-app` makes the browser start the desktop app as the host, which
is what an installed OpenPly does.
