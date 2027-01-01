// Hero boards: 100 squares each, with `data-bad` of them marked as mistakes.
for (const board of document.querySelectorAll(".board")) {
  // A fixed shuffle, so the pattern is the same on every visit.
  const order = Array.from({ length: 100 }, (_, i) => i);
  let seed = 7;
  for (let i = 99; i > 0; i--) {
    seed = (seed * 16807) % 2147483647;
    const j = seed % (i + 1);
    [order[i], order[j]] = [order[j], order[i]];
  }
  const bad = new Set(order.slice(0, Number(board.dataset.bad)));
  for (let i = 0; i < 100; i++) {
    const square = document.createElement("i");
    if ((Math.floor(i / 10) + i) % 2) square.className = "g";
    if (bad.has(i)) square.className = "bad";
    board.append(square);
  }
}

// Screenshot viewers: each button shows its own screen of the app.
for (const viewer of document.querySelectorAll(".viewer")) {
  const image = viewer.querySelector("img");
  viewer.addEventListener("click", (event) => {
    const button = event.target.closest("[data-view]");
    if (!button) return;
    for (const other of viewer.querySelectorAll("[data-view]")) other.setAttribute("aria-pressed", String(other === button));
    image.src = `img/${button.dataset.view}.webp`;
    image.alt = button.dataset.alt;
  });
}

// Point the buttons at the right installer. Without this they open the latest release page.
(async () => {
  const agent = navigator.userAgent;
  const phone = /Android|iPhone|iPad|Mobile/i.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1);
  const note = document.getElementById("download-note");
  if (phone) {
    note.textContent = "Free for Windows and Linux. Open this page on your computer to install it.";
    return;
  }
  const mac = /Mac/.test(agent);
  if (mac) note.textContent = "Free for Windows and Linux. Mac is in testing, see the questions below.";
  const system = /Windows/.test(agent)
    ? { name: "Windows", file: /x64-setup\.exe$/ }
    : /Linux/.test(agent) && !/aarch64|arm/i.test(agent)
      ? { name: "Linux", file: /\.AppImage$/ }
      : null;
  if (!system) return;
  try {
    const response = await fetch("https://api.github.com/repos/ExperiencesXP/OpenPly/releases/latest");
    if (!response.ok) return;
    const release = await response.json();
    const asset = release.assets.find((item) => system.file.test(item.name));
    if (!asset) return;
    for (const link of document.querySelectorAll("#download, [data-download]")) {
      link.href = asset.browser_download_url;
      link.textContent = `Download for ${system.name}`;
    }
    const size = Math.round(asset.size / 1048576);
    note.textContent = `Free, ${size} MB. No account needed. `;
    const other = document.createElement("a");
    other.href = release.html_url;
    other.textContent = "Other downloads";
    note.append(other);
  } catch {
    // Offline or rate-limited: the links already work.
  }
})();
