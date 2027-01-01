// A small replay of OpenPly's game review. All grades, evaluations and notes come from games.js.
{
  const NAMES = { brilliant: "is brilliant", great: "is great", best: "is best", excellent: "is excellent", good: "is good", book: "is book", inaccuracy: "is an inaccuracy", mistake: "is a mistake", miss: "is a miss", blunder: "is a blunder", forced: "is forced" };
  const KEY = new Set(["brilliant", "great", "mistake", "miss", "blunder"]);
  const BAD = new Set(["inaccuracy", "mistake", "miss", "blunder"]);
  const PIECES = { p: "pawn", n: "knight", b: "bishop", r: "rook", q: "queen", k: "king" };
  const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR";

  // Grade icons, as drawn in the app.
  const excl = (x, s) => `<g transform="translate(${x} 12) scale(${s}) translate(0 -12)"><path d="M0 6.3V13" stroke="#fff" stroke-width="2.7" stroke-linecap="round"/><circle cy="17.2" r="1.45" fill="#fff"/></g>`;
  const ques = (x, s) => `<g transform="translate(${x} 12) scale(${s}) translate(0 -12)"><path d="M-2.7 9.6a2.9 2.9 0 1 1 4.4 2.5c-1 .6-1.7 1.2-1.7 2.4" stroke="#fff" stroke-width="2.6" stroke-linecap="round" fill="none"/><circle cy="17.4" r="1.45" fill="#fff"/></g>`;
  const line = (d) => `<path d="${d}" stroke="#fff" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" fill="none"/>`;
  const solid = (d) => `<path d="${d}" fill="#fff"/>`;
  const GLYPHS = {
    brilliant: excl(8.4, 0.92) + excl(15.6, 0.92),
    great: excl(12, 1.05),
    best: solid("M12 5.6l1.9 4.5 4.9.4-3.7 3.2 1.1 4.8-4.2-2.6-4.2 2.6 1.1-4.8-3.7-3.2 4.9-.4z"),
    excellent: solid("M6.2 11.2h2.7v7.2H6.2zM10.4 11.4l2.5-5c1.4 0 2.3 1 2 2.3l-.5 2h3.2c1 0 1.8.9 1.6 1.9l-.9 4.3c-.2.9-.9 1.5-1.8 1.5h-6.1z"),
    good: line("M7.1 12.6l3.3 3.3 6.5-6.9"),
    book: solid("M5.4 8.2q3.4-1.1 6.6 1v8.4q-3.2-2.1-6.6-1zM18.6 8.2q-3.4-1.1-6.6 1v8.4q3.2-2.1 6.6-1z"),
    inaccuracy: ques(8.6, 0.88) + excl(16.1, 0.88),
    mistake: ques(12, 1.05),
    miss: line("M8.4 8.4l7.2 7.2M15.6 8.4l-7.2 7.2"),
    blunder: ques(8.4, 0.92) + ques(15.6, 0.92),
    forced: line("M7 12h9.2M12.6 8l4 4-4 4"),
  };
  const badge = (grade) => `<svg class="badge" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="11.2" fill="var(--${grade})"/>${GLYPHS[grade]}</svg>`;

  const root = document.getElementById("review");
  const $ = (selector) => root.querySelector(selector);
  const squares = $(".squares");
  const moves = $(".moves");
  const graph = $(".graph");
  const SVG = "http://www.w3.org/2000/svg";

  let game;
  let at = 0; // 0 is the starting position, n is after the nth half-move
  let mode = "view"; // view | retry | solved
  let picked = "";
  let pieces = []; // { code, square, node }

  const squareName = (file, rank) => "abcdefgh"[file] + (rank + 1);
  // Column and row on screen, counted from the top left.
  const spot = (square) => {
    const file = square.charCodeAt(0) - 97;
    const rank = Number(square[1]) - 1;
    return game.side === "white" ? [file, 7 - rank] : [7 - file, rank];
  };
  const read = (fen) => {
    const map = {};
    fen.split("/").forEach((row, r) => {
      let file = 0;
      for (const c of row) {
        if (c > "0" && c < "9") file += Number(c);
        else map[squareName(file++, 7 - r)] = c;
      }
    });
    return map;
  };
  const fenAt = (n) => (n ? game.plies[n - 1].fen : START);

  // The position after a move, for showing a better move than the one played.
  const play = (map, uci) => {
    const next = { ...map };
    const from = uci.slice(0, 2);
    const to = uci.slice(2, 4);
    const piece = next[from];
    if (piece.toLowerCase() === "p" && from[0] !== to[0] && !next[to]) delete next[to[0] + from[1]];
    if (piece.toLowerCase() === "k" && Math.abs(from.charCodeAt(0) - to.charCodeAt(0)) === 2) {
      const [a, b] = to[0] === "g" ? ["h", "f"] : ["a", "d"];
      next[b + from[1]] = next[a + from[1]];
      delete next[a + from[1]];
    }
    delete next[from];
    next[to] = uci[4] ? (piece < "a" ? uci[4].toUpperCase() : uci[4]) : piece;
    return next;
  };

  // Moves the piece images that changed, so they slide instead of jumping.
  const place = (map) => {
    const open = new Map(Object.entries(map));
    const free = [];
    for (const piece of pieces) {
      if (open.get(piece.square) === piece.code) open.delete(piece.square);
      else free.push(piece);
    }
    const kept = pieces.filter((piece) => !free.includes(piece));
    for (const [square, code] of open) {
      const index = free.findIndex((piece) => piece.code === code);
      const piece = index < 0 ? { code, node: document.createElement("img") } : free.splice(index, 1)[0];
      if (index < 0) {
        piece.node.src = `pieces/${code < "a" ? "w" : "b"}${code.toUpperCase()}.svg`;
        piece.node.alt = "";
        piece.node.draggable = false;
        squares.append(piece.node);
      }
      piece.square = square;
      kept.push(piece);
    }
    for (const piece of free) piece.node.remove();
    pieces = kept;
    for (const piece of pieces) {
      const [x, y] = spot(piece.square);
      piece.node.style.transform = `translate(${x * 100}%, ${y * 100}%)`;
    }
  };

  const arrow = (uci, kind) => {
    const [x1, y1] = spot(uci.slice(0, 2)).map((v) => v + 0.5);
    const [x2, y2] = spot(uci.slice(2, 4)).map((v) => v + 0.5);
    const length = Math.hypot(x2 - x1, y2 - y1);
    const turn = (Math.atan2(y2 - y1, x2 - x1) * 180) / Math.PI;
    return `<path class="${kind}" transform="translate(${x1} ${y1}) rotate(${turn})" d="M.28-.09H${length - 0.4}V-.25L${length - 0.06} 0 ${length - 0.4} .25V.09H.28z"/>`;
  };

  const text = (cp, mate) => {
    if (mate) return `${mate < 0 ? "−" : ""}M${Math.abs(mate)}`;
    const pawns = (Math.abs(cp) / 100).toFixed(1);
    return pawns === "0.0" ? pawns : (cp > 0 ? "+" : "−") + pawns;
  };
  const share = ({ cp, mate, over }) => (over || mate ? ((over || mate) > 0 ? 100 : 0) : 100 / (1 + Math.exp(-0.00368208 * cp)));

  const note = (title, lines, grade, score) => {
    const heading = $(".note h2");
    heading.innerHTML = grade ? badge(grade) : "";
    heading.append(title);
    if (score) {
      const value = document.createElement("span");
      value.textContent = score;
      heading.append(value);
    }
    $(".note div").replaceChildren(
      ...lines.map((words) => {
        const p = document.createElement("p");
        p.textContent = words;
        return p;
      }),
    );
  };

  function draw() {
    const move = at ? game.plies[at - 1] : null;
    const before = read(fenAt(Math.max(0, at - 1)));
    const map = mode === "retry" ? before : mode === "solved" ? play(before, move.best) : read(fenAt(at));
    place(map);

    const shown = mode === "solved" ? move.best : mode === "view" && move ? move.uci : "";
    for (const button of squares.querySelectorAll("button")) {
      const square = button.dataset.square;
      const code = map[square];
      button.className = (square.charCodeAt(0) + Number(square[1])) % 2 ? "light" : "";
      if (shown && (shown.startsWith(square) || shown.slice(2, 4) === square)) button.classList.add("moved");
      if (picked === square) button.classList.add("picked");
      button.disabled = mode !== "retry";
      button.setAttribute("aria-label", code ? `${square}, ${code < "a" ? "white" : "black"} ${PIECES[code.toLowerCase()]}` : square);
    }

    const over = $(".over");
    over.innerHTML = "";
    const mark = $(".mark");
    mark.hidden = !shown;
    if (shown) {
      const grade = mode === "solved" ? "best" : move.grade;
      const [x, y] = spot(shown.slice(2, 4));
      mark.innerHTML = badge(grade);
      mark.style.left = `${Math.min(x + 1, 7.8) * 12.5}%`;
      mark.style.top = `${Math.max(y, 0.2) * 12.5}%`;
      if (mode === "view" && BAD.has(grade)) {
        if (move.best) over.innerHTML += arrow(move.best, "better");
        if (move.reply) over.innerHTML += arrow(move.reply, "reply");
      }
    }

    const white = move ? share(move) : 50;
    $(".eval i").style.height = `${white}%`;
    $(".eval").classList.toggle("flip", game.side === "white");

    if (mode === "view") {
      if (move) note(`${move.san} ${NAMES[move.grade]}`, move.coach, move.grade, move.over ? "" : text(move.cp, move.mate));
      else note(game.title, [game.intro]);
    }
    const canRetry = Boolean(move && move.best && BAD.has(move.grade));
    $(".actions").classList.toggle("off", !canRetry);
    $('[data-do="retry"]').textContent = mode === "view" ? "Find a better move" : "Back to the game";
    $('[data-do="best"]').hidden = mode !== "retry";
    $('[data-do="back"]').disabled = at === 0;
    $('[data-do="next"]').disabled = at === game.plies.length;
    $('[data-do="key"]').textContent = game.keys.some((ply) => ply > at) ? "Next key move" : "Start again";

    for (const button of moves.querySelectorAll("button")) {
      const current = Number(button.dataset.ply) === at;
      if (current) button.setAttribute("aria-current", "true");
      else button.removeAttribute("aria-current");
      // Scroll the list only, never the page.
      if (current) moves.scrollTop = button.offsetTop - moves.clientHeight / 2 + button.offsetHeight / 2;
    }
    if (!at) moves.scrollTop = 0;
    const cursor = graph.querySelector(".cursor");
    const x = (at / game.plies.length) * 1000;
    cursor.setAttribute("x1", x);
    cursor.setAttribute("x2", x);
  }

  function go(ply) {
    at = Math.max(0, Math.min(game.plies.length, ply));
    mode = "view";
    picked = "";
    draw();
  }

  function load(next) {
    game = next;
    game.keys ??= game.plies.flatMap((move, i) => (KEY.has(move.grade) ? [i + 1] : []));
    for (const piece of pieces) piece.node.remove();
    pieces = [];

    squares.replaceChildren();
    for (let row = 0; row < 8; row++) {
      for (let column = 0; column < 8; column++) {
        const button = document.createElement("button");
        button.type = "button";
        button.dataset.square = game.side === "white" ? squareName(column, 7 - row) : squareName(7 - column, row);
        squares.append(button);
      }
    }
    const over = document.createElementNS(SVG, "svg");
    over.setAttribute("class", "over");
    over.setAttribute("viewBox", "0 0 8 8");
    over.setAttribute("aria-hidden", "true");
    const mark = document.createElement("span");
    mark.className = "mark";
    squares.append(over, mark);

    const [top, bottom] = game.side === "white" ? ["black", "white"] : ["white", "black"];
    for (const [where, color] of [["top", top], ["bottom", bottom]]) {
      const player = $(`[data-player="${where}"]`);
      player.className = `player ${color}`;
      player.textContent = game[color];
    }

    moves.replaceChildren();
    game.plies.forEach((move, i) => {
      if (i % 2 === 0) moves.append(document.createElement("li"));
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.ply = i + 1;
      button.innerHTML = badge(move.grade);
      button.append(move.san);
      button.setAttribute("aria-label", `${move.san} ${NAMES[move.grade]}`);
      moves.lastElementChild.append(button);
    });

    const points = [50, ...game.plies.map(share)].map((white, i) => [(i / game.plies.length) * 1000, 100 - white]);
    graph.innerHTML =
      `<path d="M0 100L${points.map((p) => p.join(" ")).join("L")}L1000 100z"/><line class="middle" x1="0" x2="1000" y1="50" y2="50"/><line class="cursor" y1="0" y2="100"/>` +
      game.keys.map((ply) => `<line class="dot" x1="${points[ply][0]}" x2="${points[ply][0]}" y1="${points[ply][1]}" y2="${points[ply][1]}" style="stroke:var(--${game.plies[ply - 1].grade})"/>`).join("");
    for (const button of $(".games").children) button.setAttribute("aria-pressed", String(button.dataset.game === game.id));
    go(game.start);
  }

  squares.addEventListener("click", (event) => {
    const square = event.target.closest("button")?.dataset.square;
    if (!square || mode !== "retry") return;
    const move = game.plies[at - 1];
    const map = read(fenAt(at - 1));
    const mine = (code) => code && (code < "a") === (at % 2 === 1);
    if (mine(map[square])) {
      picked = picked === square ? "" : square;
    } else if (picked) {
      const tried = picked + square;
      picked = "";
      if (tried === move.best.slice(0, 4)) {
        mode = "solved";
        note("You found it", [`${move.bestSan} was the engine’s choice here. ${move.san} was played.`], "best");
      } else if (tried === move.uci.slice(0, 4)) {
        note("That’s the one that was played", ["There’s something better. Try another move."]);
      } else {
        note("Not that one", ["The engine prefers a different move. Try again, or press Show best."]);
      }
    }
    draw();
  });

  root.addEventListener("click", (event) => {
    const button = event.target.closest("button");
    if (!button) return;
    if (button.dataset.ply) go(Number(button.dataset.ply));
    if (button.dataset.game) load(GAMES.find((entry) => entry.id === button.dataset.game));
    const move = at ? game.plies[at - 1] : null;
    switch (button.dataset.do) {
      case "back": go(at - 1); break;
      case "next": go(at + 1); break;
      case "key": go(game.keys.find((ply) => ply > at) ?? 0); break;
      case "best":
        mode = "solved";
        picked = "";
        note(`${move.bestSan} was better`, move.coach.slice(0, 2), "best");
        draw();
        break;
      case "retry":
        if (mode !== "view") { go(at); break; }
        mode = "retry";
        note("Find a better move", [`${at % 2 ? "White" : "Black"} to play. Choose a piece, then the square it should go to.`]);
        draw();
        break;
    }
  });
  root.addEventListener("keydown", (event) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!step || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    go(at + step);
  });
  graph.addEventListener("click", (event) => {
    const box = graph.getBoundingClientRect();
    go(Math.round(((event.clientX - box.left) / box.width) * game.plies.length));
  });

  for (const entry of GAMES) {
    const button = document.createElement("button");
    button.type = "button";
    button.dataset.game = entry.id;
    button.textContent = entry.label;
    $(".games").append(button);
  }
  load(GAMES[0]);
}
