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
- Existing Rust notes contain rendered text. For an exact, standalone, parameter-free sentence
  in [copy.rs](../crates/openply-coach/src/copy.rs), add its literal text to English under
  `coach.copy.*` and translate that key. The adapter in `i18n/coach.ts` only matches complete
  spans. Keep punctuation and capitalization exact. For new variable prose, pass a stable
  template identifier and structured facts from the producer before translating it. Avoid
  inferring facts from fragments of English.
- Unrecognized engine prose, imported comments and generated Insights findings keep their
  source language. The translated summary shows the result and the original move links with
  the complete English note available underneath. Voice model availability is independent of
  the UI language.

## Verify

From the repository root run

```sh
npm --prefix apps/openply/ui test
npm --prefix apps/openply/ui run build
```

The Checks workflow runs both commands. The catalog tests check keys, plural shapes, nonempty
strings, placeholder names and multiplicity, fallback, live switching and Coach rendering.
