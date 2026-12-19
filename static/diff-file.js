// <diff-file src="/d" file="src/retry.rs">: one file of a nu_plugin_diff diff,
// or with no `file`, every file in one scroller, one after another.
//
// The page holds only the rows near the view. It asks the server for the
// window of rows at its scroll position and places the HTML it gets; the
// diff, its colors and its layout stay in the plugin.
//
// The server under `src` answers:
//   GET {src}/live                 SSE, event "tick": the diff's info, at once
//                                  and each time it changes (as it loads)
//   GET {src}/win?y&vh&file&fp&lead
//                                  {fp, top, bot, total, cur, head, html}, or
//                                  {unchanged: true}. Pixels: y is the top of
//                                  the view; the window covers top..bot.
//
// With mode=push the page keeps one stream for the view instead, and the
// server pushes the rows on it:
//   GET  {src}/view?id             SSE: "tick" as /live, and "win" carrying
//                                  what /win answers, for each POST below
//   POST {src}/view?id&y&vh&file&fp&lead
//                                  204: where the view is now
//
// The scroll area is squeezed, as in nu_plugin_ghostty's <ghostty-term> and
// largediff's /anchor/ viewer (after CodeMirror 6's BigScaler): a browser
// can't make an element millions of pixels tall, so the spacer is at most
// `cap` pixels. The window sits at its real height and only the gaps above
// and below it are squeezed, so scrolling within it is the browser's own,
// 1:1. A window that lands mid-gesture goes where the row at the top of the
// view already is, so nothing moves; at rest the gaps go back to the even
// squeeze.
//
// Attributes, each also a property:
//   src   the server path above
//   file  a file's path or number; empty for the whole diff. Changing it
//         starts the new file at its top.
//   cap   the most pixels the scroll area takes (default 4,000,000)
//   mode  "push" for the one-stream protocol above; otherwise the page asks
//
// Methods:
//   jump(y)  scroll to pixel y of the diff (a file's `data-top` in <diff-files>)
// Events:
//   diff-at  {detail: {file}}: the file at the top of the view changed
//
// A plain custom element: a page loads it with
//   <script type=module src="/static/diff-file.js"></script>

const attr = (el, name) => (el.getAttribute(name) || "").trim();

class DiffFile extends HTMLElement {
  static observedAttributes = ["file"];

  get src() { return attr(this, "src"); }
  set src(v) { this.setAttribute("src", v); }
  get file() { return attr(this, "file"); }
  set file(v) { this.setAttribute("file", v); }
  get cap() { return attr(this, "cap"); }
  set cap(v) { this.setAttribute("cap", v); }

  connectedCallback() {
    this._live = setup(this);
  }

  disconnectedCallback() {
    this._live?.stop();
    this._live = null;
  }

  attributeChangedCallback(name, old, value) {
    if (name === "file" && old !== value) this._live?.restart();
  }

  jump(y) {
    this._live?.jump(y);
  }
}

// The element's insides while it is on the page. Returns what the element
// calls back into: jump, restart (a new file) and stop.
function setup(host) {
  const cleanups = [];
  const cleanup = (fn) => cleanups.push(fn);
  const src = host.src.replace(/\/$/, "");
  host.innerHTML = `<div class="dhead"></div><div class="scroll" tabindex="-1"><div class="spacer"></div><div class="win"></div></div>`;
  const headEl = host.querySelector(".dhead");
  const box = host.querySelector(".scroll");
  const spacer = host.querySelector(".spacer");
  const win = host.querySelector(".win");

  // target: a jump's pixel, held until the window that covers it lands, since
  // the squeeze can't place a pixel outside the window exactly
  const st = { total: 0, top: -1, bot: -1, fp: "", cur: -1, busy: false, again: false, target: null };

  // ---- the two ways to get a window: ask for it, or say where the view is
  // and take the next window the server pushes (mode=push). A push that
  // never comes, as when the POST beat the stream's subscription, is
  // posted again.
  const push = host.getAttribute("mode") === "push";
  const id = push ? (crypto.randomUUID?.() ?? String(Math.random()).slice(2)) : "";
  let waiting = null;
  const ask = push
    ? (q) => new Promise((resolve, reject) => {
        q.set("id", id);
        const post = () => fetch(`${src}/view?${q}`, { method: "POST" }).catch(reject);
        const retry = setInterval(post, 1000);
        waiting = (r) => { clearInterval(retry); resolve(r); };
        post();
      })
    : async (q) => (await fetch(`${src}/win?${q}`)).json();

  // ---- the squeeze: document pixels to scroller pixels and back.
  // g: {o, b, total, span, dTop, dBot}
  const REST = 300;
  // screens of drawn rows left ahead when the next window is asked for
  const AHEAD = 1;
  let lastSeen = 0;
  let g = null, lastScroll = 0, restTimer = 0, lastWrote = -1, lastY = 0;
  const geo = (dTop) => {
    const total = st.total;
    const span = Math.max(Math.min(total, Number(host.cap) || 4_000_000), 1);
    const o = Math.max(0, st.top), b = Math.max(o, st.bot);
    const wh = b - o;
    if (!(total > span && span > wh)) return { o, b, total, span: Math.max(total, 1), dTop: o, dBot: b };
    const even = Math.round(o * (span - wh) / (total - wh));
    const top = Math.min(Math.max(dTop ?? even, 0), span - wh);
    return { o, b, total, span, dTop: top, dBot: top + wh };
  };
  const fromDOM = (g, n) => {
    if (n < g.dTop) return g.dTop > 0 ? n * g.o / g.dTop : 0;
    if (n <= g.dBot) return g.o + (n - g.dTop);
    const gap = g.span - g.dBot;
    return gap > 0 ? g.b + (n - g.dBot) * (g.total - g.b) / gap : g.b;
  };
  const toDOM = (g, y) => {
    if (y < g.o) return g.o > 0 ? y * g.dTop / g.o : 0;
    if (y <= g.b) return g.dTop + (y - g.o);
    const gap = g.total - g.b;
    return gap > 0 ? g.dBot + (y - g.b) * (g.span - g.dBot) / gap : g.dBot;
  };
  const place = (next, y) => {
    g = next;
    spacer.style.height = g.span + "px";
    win.style.top = g.dTop + "px";
    if (y == null) return;
    const t = toDOM(g, y);
    if (Math.abs(box.scrollTop - t) > 1) { box.scrollTop = t; lastWrote = box.scrollTop; }
  };
  const docY = () => Math.round(fromDOM(g || geo(null), box.scrollTop));

  // ---- asking for rows: one request in flight; a newer need waits for it
  const covers = (y) => st.top >= 0 && y >= st.top && y + box.clientHeight <= st.bot;
  const fetchWindow = async (force) => {
    if (st.busy) { st.again = true; return; }
    const y = st.target ?? docY();
    if (!force && covers(y)) return;
    st.busy = true;
    try {
      // lean the window the way the reader is going
      const dy = y - lastY;
      const lead = Math.abs(dy) < 50 ? 0 : Math.sign(dy) * (Math.abs(dy) > box.clientHeight ? 2 : 1);
      lastY = y;
      const q = new URLSearchParams({ y, vh: box.clientHeight || 600, file: host.file || "", fp: st.fp, lead });
      const r = await ask(q);
      if (r.error) throw new Error(r.error);
      if (!r.unchanged) {
        const old = g;
        win.innerHTML = r.html;
        if (r.head != null) serverHead = r.head;
        st.fp = r.fp; st.top = r.top; st.bot = r.bot; st.total = r.total;
        // The reader may have scrolled on while this was in flight, so read
        // where they are now through the squeeze they scrolled under.
        const now = old ? Math.round(fromDOM(old, box.scrollTop)) : y;
        if (st.target != null) {
          place(geo(null), st.target);
          st.target = null;
        } else if (performance.now() - lastScroll >= REST || !old) {
          place(geo(null), now);
        } else {
          // mid-gesture: place the window so nothing on screen moves
          if (now >= st.top && now <= st.bot) place(geo(box.scrollTop - (now - st.top)), now);
          else { place(geo(toDOM(old, st.top))); st.again = true; }
        }
        syncHead();
      }
    } catch (e) {
      win.innerHTML = `<div class="derr">${String(e.message || e).replace(/</g, "&lt;")}</div>`;
    }
    st.busy = false;
    if (st.again) { st.again = false; fetchWindow(true); }
  };

  // The header that stays put shows the file at the top of the view, and
  // only once that file's own header has scrolled out of sight; while the
  // own header is in view, one is enough.
  let serverHead = "";
  const syncHead = () => {
    const top = box.getBoundingClientRect().top;
    const sec = [...win.querySelectorAll("section.vfile")].find((e) => {
      const r = e.getBoundingClientRect();
      return r.top <= top + 1 && r.bottom > top + 1;
    });
    if (!sec) { headEl.innerHTML = ""; return; }
    const own = sec.querySelector(":scope > .vhead");
    if (own && own.getBoundingClientRect().top >= top - 1) headEl.innerHTML = "";
    else headEl.innerHTML = own ? own.outerHTML : serverHead;
    const f = Number(sec.dataset.file);
    if (f !== st.cur) {
      st.cur = f;
      host.dispatchEvent(new CustomEvent("diff-at", { bubbles: true, detail: { file: f } }));
    }
  };

  box.addEventListener("scroll", () => {
    syncHead();
    if (box.scrollTop !== lastWrote) {
      lastScroll = performance.now();
      clearTimeout(restTimer);
      restTimer = setTimeout(() => { if (g) place(geo(null), docY()); fetchWindow(true); }, REST);
    }
    // Ask for the next rows while a screen of drawn rows is still ahead, so
    // the answer can land before the reader runs off the end.
    const y = docY(), vh = box.clientHeight, dir = Math.sign(y - lastSeen);
    lastSeen = y;
    const short = st.top >= 0 && (dir > 0
      ? Math.min(y + vh * (1 + AHEAD), st.total) > st.bot
      : dir < 0 && Math.max(y - vh * AHEAD, 0) < st.top);
    if (!covers(y) || short) fetchWindow(true);
  }, { passive: true });
  cleanup(() => clearTimeout(restTimer));
  const resize = new ResizeObserver(() => fetchWindow(true));
  resize.observe(box);
  cleanup(() => resize.disconnect());

  const jump = (y) => {
    st.fp = "";
    st.target = Math.max(0, Number(y) || 0);
    place(geo(null), st.target);
    st.top = -1;
    fetchWindow(true);
    box.focus({ preventScroll: true });
  };

  // a new file: start at its top
  const restart = () => {
    st.fp = ""; st.top = -1; st.total = 0; st.cur = -1; st.target = 0;
    headEl.innerHTML = ""; serverHead = "";
    place(geo(null), 0);
    box.scrollTop = 0;
    fetchWindow(true);
  };

  // ---- the live stream: the diff grew, or was opened again
  const live = new EventSource(push ? `${src}/view?id=${id}` : `${src}/live`);
  live.addEventListener("win", (ev) => { const w = waiting; waiting = null; w?.(JSON.parse(ev.data)); });
  live.addEventListener("tick", (ev) => {
    const t = JSON.parse(ev.data);
    host.classList.toggle("loading", !t.loaded);
    fetchWindow(true);
  });
  cleanup(() => live.close());

  return { jump, restart, stop: () => cleanups.forEach((fn) => fn()) };
}

customElements.define("diff-file", DiffFile);
