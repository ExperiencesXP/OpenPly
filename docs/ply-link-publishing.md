# Publishing the browser extension

What the maintainer has to do to put `extension/` in the browser stores. Nothing has been submitted,
signed or registered. Store rules change: check each linked page before starting.

## Before any store

1. Build the upload folders with `node extension/tools/package.mjs` and zip the **contents** of each
   one, so `manifest.json` is at the top: `cd target/extension/firefox && zip -r ../firefox.zip .`
2. Try a finished and a running game on the real sites. Development used fake pages only, and
   Chess.com's game record is undocumented.
3. Raise `version` in `extension/manifest.json` for every upload. It is separate from the app's.
4. Have ready: the 128 px icon (`extension/icons/128.png`), at least one 1280 x 800 screenshot, a
   support address, and a public privacy policy page (draft below).
5. Ship an OpenPly release that contains the host **before** the extension becomes public.

## Firefox (addons.mozilla.org)

Release versions of Firefox only install [signed](https://extensionworkshop.com/documentation/publish/)
add-ons, listed or not.

* **Needs:** a Mozilla account on the AMO Developer Hub.
* **Listed** gives a store page and automatic updates. **Unlisted**
  ([self-distribution](https://extensionworkshop.com/documentation/publish/self-distribution/)) is
  checked automatically and returns a signed `.xpi` to attach to a GitHub release.
* **ID:** `openply-link@experiencesxp.github.io`, already in the manifest and allowed by the host.
  The first account that uploads it owns it. Do not change it.
* **Source code:** nothing is minified or generated, so there is nothing extra to supply.
* **Data question:** the manifest declares `websiteContent` as required, because a game's record
  leaves the browser for another program, even though that program is on the same computer. Firefox
  shows this when installing. The
  [consent page](https://extensionworkshop.com/documentation/develop/firefox-builtin-data-consent/)
  does not clearly settle local programs; ask the reviewers if `none` would be right.
* **Signing by command:** `web-ext sign` needs an API key and secret from the Developer Hub. Keep
  them in the release environment's secrets, never in the repository.

## Chrome Web Store (also serves Brave and Chromium)

* **Needs:** a Google account with 2-step verification and a one-time
  [registration fee](https://developer.chrome.com/docs/webstore/register) (5 USD when checked). The
  account's email address cannot be changed later, so use a project address.
* **The ID changes.** The store creates its own key. The current `key` in the manifest only keeps
  unpacked copies on one ID, and its private half was not kept, so the store cannot take it over.
  After the first upload, before publishing:
  1. copy the public key from the item's *Package* page into `key` in `extension/manifest.json`;
  2. set `PINNED_CHROMIUM_EXTENSION_ID` in `crates/openply-link/src/manifest.rs` to the new ID, and
     update the ID in `extension/tests/manifest.test.mjs`, `extension/README.md`,
     `spec/link/VERSION`, `spec/link/README.md` and the UI's `previewSource.ts`;
  3. release OpenPly with that change. Existing Chromium registrations then show **Needs repair**.
* **Single purpose:** "Send the finished chess game you are looking at to OpenPly on this computer,
  and open its review."
* **Permission reasons:** use the table in [extension/README.md](../extension/README.md). Remote
  code: none.
* **Data use:** website content, sent only to a program on the user's computer when they click. Not
  sold, not used for anything else.
* Reviewers cannot see much without the app. Say in the notes that OpenPly must be installed, where
  to get it, and which button to press in Settings.

## Microsoft Edge Add-ons (optional)

Edge can install from the Chrome Web Store, so this is only worth it for an own Edge listing.

* **Needs:** a Microsoft account in Partner Center;
  [registration is free](https://learn.microsoft.com/microsoft-edge/extensions/publish/create-dev-account).
* **Another ID.** Edge assigns its own, and the host manifest
  [must name every store's ID](https://learn.microsoft.com/microsoft-edge/extensions/developer-guide/native-messaging).
  The host pins one Chromium ID today, so `PINNED_CHROMIUM_EXTENSION_ID` has to become a list first.

## Privacy policy (draft)

> The OpenPly extension works only when you click its button. It then reads the address of the
> current tab. If that is a Chess.com or Lichess game, it asks that site for the record of that game.
> A game that is still being played is not read further. When you press Send, the finished game
> (moves, clock times, player names, ratings, result) goes to the OpenPly app on your computer. The
> extension stores nothing, has no analytics, and sends nothing to the developers or anyone else.
