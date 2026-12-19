// Regenerates spec/link/fixtures/ids/cases.json and crates/openply-core/tests/fixtures/*.json
// from OpenSkak's own TypeScript implementation. Run it with Node 22+ from this directory:
//
//   node spec/link/fixtures/ids/generate.mjs
//
// It bundles `src/core/ids.ts` and `src/core/export.ts` with the esbuild already installed in the
// OpenSkak checkout (nothing is added to that repo, nothing is installed) and prints the fixtures
// into OpenPly. Set OPENPLY_OPENSKAK_DIR to the OpenSkak checkout; it defaults to a sibling `openskak`
// directory next to this repository.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "..", "..", "..", "..");
const SK = process.env.OPENPLY_OPENSKAK_DIR ?? path.resolve(repoRoot, "..", "openskak");
const OUT = path.join(repoRoot, "spec", "link", "fixtures", "ids", ".build");

const require = createRequire(SK + "/");
const esbuild = require("esbuild");
mkdirSync(OUT, { recursive: true });

async function bundle(entry, name) {
  const outfile = path.join(OUT, `${name}.mjs`);
  await esbuild.build({
    entryPoints: [path.join(SK, entry)],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile,
    logLevel: "silent",
  });
  return import(pathToFileURL(outfile).href);
}

const ids = await bundle("src/core/ids.ts", "ids");
const exp = await bundle("src/core/export.ts", "export");

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const BLACK_START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1";
const MID_FEN = "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R w KQkq - 6 5";

const std4 = ["e4", "e5", "Nf3", "Nc6"];
const longSans = [];
for (let i = 0; i < 40; i += 1) longSans.push(...["Nf3", "Nf6", "Ng1", "Ng8"]);
const single = ["e4"];

function key(over = {}) {
  return { white: "Alice", black: "Bob", date: "2024.05.01", result: "1-0", initialFen: START, sans: std4, ...over };
}

// [name, key, link (null = absent)]
const identityCases = [
  ["plain-standard", key(), null],
  ["unicode-names", key({ white: "Ünïcode Nàme", black: "日本語プレイヤー" }), null],
  ["emoji-names", key({ white: "Magnus 🐺", black: "Hikaru 🐴" }), null],
  ["name-case-and-space", key({ white: "  ALICE ", black: "bOb  " }), null],
  ["missing-date", key({ date: "" }), null],
  ["unknown-date-header", key({ date: "????.??.??" }), null],
  ["fen-start-black", key({ initialFen: BLACK_START }), null],
  ["fen-start-midgame", key({ initialFen: MID_FEN }), null],
  ["empty-movelist", key({ sans: [] }), null],
  ["single-move", key({ sans: single }), null],
  ["long-game", key({ white: "Long Game", sans: longSans }), null],
  ["draw-result", key({ result: "1/2-1/2" }), null],
  ["black-wins", key({ result: "0-1" }), null],
  ["link-chesscom-live", key(), "https://www.chess.com/game/live/123456789"],
  ["link-chesscom-daily", key(), "https://www.chess.com/game/daily/987654321"],
  ["link-chesscom-white-suffix", key(), "https://chess.com/game/live/123456789/white"],
  ["link-chesscom-black-query", key(), "https://www.chess.com/game/live/123456789/black?utm_source=x"],
  ["link-chesscom-query-fragment", key(), "https://www.chess.com/game/live/123456789?ref=share#foo"],
  ["link-chesscom-mobile-subdomain", key(), "https://m.chess.com/game/daily/555000111"],
  ["link-chesscom-analysis-path", key(), "https://www.chess.com/analysis/game/live/444555666"],
  ["link-chesscom-numeric-path", key(), "https://www.chess.com/1234567"],
  ["link-chesscom-short-id", key(), "https://www.chess.com/game/live/1234"],
  ["link-lichess-basic", key(), "https://lichess.org/ABCD1234"],
  ["link-lichess-white", key(), "https://lichess.org/abcd1234/white"],
  ["link-lichess-black", key(), "https://lichess.org/abcd1234/black"],
  ["link-lichess-white-fragment", key(), "https://lichess.org/abcd1234/white#12"],
  ["link-lichess-trailing-slash", key(), "https://lichess.org/abcd1234/"],
  ["link-lichess-long-id", key(), "https://lichess.org/AbCdEfGh1234?x=1"],
  ["link-lichess-too-short", key(), "https://lichess.org/abc"],
  ["link-other-host", key(), "https://example.com/game/123456"],
  ["link-not-a-url", key(), "not a url"],
  ["link-openskak-scheme", key(), "openskak://chesscom/123456789"],
  ["link-empty", key(), ""],
  ["link-padded", key(), "  https://lichess.org/abcd1234  "],
  ["link-unicode-names", key({ white: "Ólafur Þór", black: "Ana María" }), "https://lichess.org/zzzz9999"],
];

const cases = identityCases.map(([name, k, link]) => {
  const parsed = {
    white: k.white,
    black: k.black,
    date: k.date,
    result: k.result,
    initialFen: k.initialFen,
    moves: k.sans.map((san) => ({ san })),
    source: "pgn",
  };
  if (link !== null) parsed.link = link;
  const identity = ids.gameIdentityForParsed(parsed);
  return {
    name,
    key: k,
    link,
    expected: {
      id: identity.id,
      source: identity.source,
      externalId: identity.externalId,
      alternateIds: identity.alternateIds,
      canonicalKey: ids.canonicalGameKey(parsed),
    },
  };
});

const storedCases = [
  { name: "stored-dated-and-undated", ratedAt: 1714521600000 },
  { name: "stored-midnight-utc", ratedAt: 1704067200000 },
  { name: "stored-late-utc-day", ratedAt: 1704153599999 },
  { name: "stored-epoche-zero", ratedAt: 0 },
  { name: "stored-negative", ratedAt: -5 },
  { name: "stored-unicode", ratedAt: 1714521600000, white: "Ünïcode Nàme", black: "日本語プレイヤー" },
  { name: "stored-black-start", ratedAt: 1583020800000, initialFen: BLACK_START },
].map((c) => {
  const game = {
    white: c.white ?? "Alice",
    black: c.black ?? "Bob",
    result: "1-0",
    initialFen: c.initialFen ?? START,
    ratedAt: c.ratedAt,
    moves: std4.map((san) => ({ san })),
  };
  return {
    name: c.name,
    white: game.white,
    black: game.black,
    result: game.result,
    initialFen: game.initialFen,
    ratedAt: c.ratedAt,
    sans: std4,
    contentIds: ids.contentGameIdsForStoredGame(game),
  };
});

const hashValues = [
  "",
  "a",
  "game-1",
  "game-2",
  "white:alice|black:bob|date:2024.05.01|result:1-0|fen:" + START + "|moves:e4 e5 Nf3 Nc6",
  "Ünïcode Nàme",
  "日本語プレイヤー",
  "Magnus 🐺",
  "x".repeat(4096),
].map((value) => ({ value, hash: ids.hashString(value) }));

const profile = {
  id: "stockfish-wasm",
  version: "16.1",
  weightsHash: "abc123",
  backend: "wasm",
  threads: 1,
  hashMb: 64,
  epCurveVersion: "1",
  protocolVersion: 1,
};

const linkedGame = {
  id: "chesscom:123456789",
  source: "chesscom",
  pgn: '[Event "Live Chess"]\n[Site "Chess.com"]\n[Date "2024.05.01"]\n[White "Alice"]\n[Black "Bob"]\n[Result "1-0"]\n[TimeControl "180+2"]\n\n1. e4 {[%clk 0:02:59.6]} e5 {[%clk 0:02:58.4]} 2. Nf3 Nc6 1-0',
  white: "Alice",
  black: "Bob",
  userColor: "w",
  timeControl: { initial: 180, increment: 2, family: "blitz" },
  rated: true,
  result: "1-0",
  termination: "Alice won by checkmate",
  ratedAt: 1714521600000,
  initialFen: START,
  moves: [
    { san: "e4", uci: "e2e4", fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1", clkMs: 179600 },
    { san: "e5", uci: "e7e5", fen: "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2", clkMs: 178400 },
    { san: "Nf3", uci: "g1f3", fen: "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2" },
    { san: "Nc6", uci: "b8c6", fen: "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3" },
  ],
  opening: { eco: "C20", name: "King's Pawn Game", ply: 4 },
  importedAt: 1714521700000,
  updatedAt: 1714521700000,
};

const unicodeGame = {
  id: "lichess:abcd1234",
  source: "lichess",
  pgn: "",
  white: "Ünïcode Nàme",
  black: "日本語プレイヤー",
  userColor: null,
  timeControl: { initial: 86400, increment: 0, family: "daily" },
  rated: false,
  result: "1/2-1/2",
  ratedAt: 0,
  initialFen: BLACK_START,
  moves: [],
  importedAt: 1714521800000,
  updatedAt: 1714521800000,
};

const singleEnvelope = exp.serializeGameJson(linkedGame, { now: 1714521900000 });
const collection = exp.exportGamesJson([linkedGame, unicodeGame], 1714521900000);

// The fixtures must be known-good input for OpenSkak itself.
const canonical = (v) =>
  Array.isArray(v)
    ? v.map(canonical)
    : v && typeof v === "object"
      ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, canonical(v[k])]))
      : v;
const parsedSingle = exp.parseGameExport(singleEnvelope);
if (JSON.stringify(canonical(parsedSingle.game)) !== JSON.stringify(canonical(linkedGame))) {
  throw new Error("single envelope does not round-trip in OpenSkak");
}

const payload = {
  generatedFrom: "openskak src/core/ids.ts + src/core/export.ts (bundled with esbuild)",
  gameFormat: exp.GAME_EXPORT_FORMAT,
  collectionFormat: exp.COLLECTION_EXPORT_FORMAT,
  hashCases: hashValues,
  cases,
  storedCases,
  envelope: {
    singleGame: singleEnvelope,
    collection,
    evalsNote: "PlyEval arrays are not mapped by openply-core",
    profile,
  },
};

writeFileSync(path.join(here, "cases.json"), JSON.stringify(payload, null, 2) + "\n", "utf8");

const fixtureDir = path.join(repoRoot, "crates", "openply-core", "tests", "fixtures");
mkdirSync(fixtureDir, { recursive: true });
writeFileSync(path.join(fixtureDir, "openskak.game.v1.json"), singleEnvelope, "utf8");
writeFileSync(path.join(fixtureDir, "openskak.games.v1.json"), collection, "utf8");

console.log(`cases: ${cases.length}, stored: ${storedCases.length}, hashes: ${hashValues.length}`);
