// Progressive enhancement: the same useful HTML is available to people and crawlers.
// While the WASM app loads, the loading screen (#opening) covers that text; once
// RavenRS has sized its canvas the text is hidden and the loading screen fades.
// If the app cannot start, the text stays as the fallback.
const intro = document.querySelector("[data-raven-intro]");
const opening = document.getElementById("opening");
const canvas = document.getElementById("raven-canvas");
let settled = false;

function finish(started) {
  if (settled) return;
  settled = true;
  observer.disconnect();
  clearTimeout(slow);
  if (started) {
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        intro.hidden = true;
        opening?.classList.add("done");
        if (globalThis.__ravenPlaygroundURL)
          history.replaceState(null, "", globalThis.__ravenPlaygroundURL);
        document.documentElement.classList.remove("raven-fallback");
      }),
    );
  } else {
    opening?.classList.add("done");
  }
}

function check() {
  if (canvas && (canvas.width !== 300 || canvas.height !== 150)) finish(true);
  // The platform shows .raven-error when WebGPU/WebGL2 is missing; the page
  // script marks #opening done when init() fails.
  else if (document.querySelector(".raven-error")) finish(false);
  else if (opening?.classList.contains("done")) finish(false);
}

const observer = new MutationObserver(check);
// On a slow connection, say so and offer the guide instead of an endless pulse.
const slow = setTimeout(() => {
  if (settled || !opening) return;
  const hint = document.createElement("p");
  hint.className = "raven-slow";
  hint.innerHTML =
    'Still loading the interactive page. <a href="#" data-raven-read>Read it as text</a> meanwhile.';
  hint.querySelector("a").addEventListener("click", (event) => {
    event.preventDefault();
    finish(false);
  });
  opening.firstElementChild?.append(hint);
  opening.removeAttribute("aria-hidden");
}, 12000);

if (intro) {
  observer.observe(document.body, {
    attributes: true,
    childList: true,
    subtree: true,
    attributeFilter: ["width", "height", "class"],
  });
  check();
} else {
  clearTimeout(slow);
}
