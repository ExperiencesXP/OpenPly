# Translating OpenPly

Choose **Settings → Appearance → Language**. The selector lists languages by their own names.
System default uses the language of the active regional locale, such as Spanish for `es-MX`.
Unsupported languages use English. The explicit choice is saved locally in `openply.language`.
Changing it refreshes the navigation, Library, Import, settings, review summary, Coach and Insights without
closing the game. Number and date formats continue to follow the regional locale.

## Add a catalog

Work in [apps/openply/ui/src/i18n](../apps/openply/ui/src/i18n).

1. Copy `en.ts` to a file named after the lowercase language subtag, for example `fr.ts`.
   Follow `es.ts` for the type-only import of `Catalog`, the exported constant name and
   `as const satisfies Required<Catalog>`. Translate every value, keeping keys unchanged.
2. Add the native name to `languages` in `locale.ts`. Import the catalog in `messages.ts` and
   add it to `catalogs`. This also adds the language to the selector and the coverage test.
3. Keep every placeholder, including repeated ones. Reorder them as needed. For example,
   `engine.busy` can be `"{name} analyse."`. Give counted entries an `other` form and the
   relevant plural categories for the language. Keep the same placeholders in each form.
   Use `tn('count.games', n)` for a count and `t('nav.settings')` for a label.
4. Run the tests and build below. Check the selector, a reload, a narrow window, keyboard
   focus, the review summary and an Insights filter. In the browser preview use
   `?locale=fr-CA#/settings?section=appearance` with System default to check regional matching.

## Add or change text

English keys define the TypeScript `MessageKey` union. Add a descriptive key in every catalog
and translate whole sentences. Include titles, placeholders and accessible labels. Leave action
IDs, canonical class IDs, SAN, UCI, FEN and PGN untouched. Call `t` when rendering so a language
switch can take effect. For cached markup, subscribe with `onLocaleChange` or include
`documentLanguage()` in the cache key. The `tr` import in some views is an alias for `t`.

Catalog values are plain text. Keep markup in view code. Use `textContent` for text or
`escapeHtml` when interpolating untrusted values into HTML. Keep translator text free of
HTML, including inline event handlers. A missing runtime key falls back to English, but the
bundled catalogs must pass exact key and placeholder checks.

## Localize Coach templates

- For a new prompt use a `coach.*` key, for example `coach.practice.reply` with `{san}` and
  `{reply}`. Supply only facts already verified by the engine or legal move replay. See
  [practicePlan.ts](../apps/openply/ui/src/logic/practicePlan.ts).
- Preserve move, square and evaluation spans so hovering a move still draws the correct arrow.
  The UI resolves class tokens with the user's custom labels. `coach.headline` controls how
  the localized label follows the move. Check both HTML and plain speech in `catalogs.test.ts`.
- The coach's own sentences are written in Rust. Every English template in
  [openply-coach](../crates/openply-coach/src) is the key of its translations in
  [translations/*.txt](../crates/openply-coach/src/translations): an `en` line, then `es` and `de`.
  A translation puts the same values where its grammar needs them; the tokens for cases, articles,
  genders and verb forms are explained at the top of
  [lang.rs](../crates/openply-coach/src/lang.rs). The page sends its language with each request and
  the choice of sentence never depends on it, so every language states the same facts.
- `cargo test -p openply-coach language_tests` finds a sentence without a translation, leftover
  English, a missing value, other facts than the English and lost variety. Changing an English
  template means changing its `en` line too. [coach-samples.md](coach-samples.md) has conversations
  to read; the comment on `samples_for_native_speakers` says how to write it again.
- Wikibooks opening texts are English and not part of the catalogs. With **Settings → Coach AI →
  Offer to translate Wikibooks opening texts**, readers can have their own model translate one
  on request, into the interface language or any language typed there. Moves stay in English notation (`Nf3`), like everywhere else in
  the app, and [opening_translation.rs](../apps/openply/src-tauri/src/opening_translation.rs)
  refuses an answer whose moves differ, in any script. A new interface language needs an entry in
  `coach_ai::language_name`, which names it to the model.
- The facts and the coach's note sent to an AI model stay English (`Settings::coach_voice`). The
  conversation is sent as the reader saw it, with the built-in answers in their language.
- `coach.copy.*` only serves text stored by older versions: the adapter in `i18n/coach.ts` matches
  complete spans. Do not add to it.
- Read-aloud only uses a voice of the text's language: the downloaded or system voice chosen for it in
  Settings → Voice (`optionsFor` in `ui/voice.ts`). `logic/speechLanguage.ts` lists the languages, which are more
  than the interface's. A downloadable voice in a new language needs its eSpeak dictionary in
  `tools/espeak-data.mjs`. Selected text is read in the language of its nearest `lang` attribute,
  so mark text in another language. `WORDS` in `logic/speech.ts` says moves and scores.
- The browser preview has a small stand-in coach of its own, which speaks English only.
- Imported comments and text from older versions keep their language. A summary in English stands
  below a translated result and its move links.

## Verify

From the repository root run

```sh
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
```

The Checks workflow runs both commands. The catalog tests check keys, plural shapes, nonempty
strings, placeholder names and multiplicity, fallback, live switching and Coach rendering.
