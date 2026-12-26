// The home screen in the hero: the wallpaper comes from the device's renderer (wallpaper.wasm in a
// worker), and the page takes its colours from the wallpaper's scheme the way the system does. Also
// the clock and the theme switch.
(() => {
  const W = 1280, H = 800;
  const root = document.documentElement;
  const canvas = document.getElementById('wall');
  const ctx = canvas.getContext('2d');
  const hex = (c) => '#' + c.map((x) => Math.round(x).toString(16).padStart(2, '0')).join('');
  let scheme = null;

  // ---- colours: dark uses the device's own scheme; light keeps the mist and darkens the accent
  // until it reads
  const lum = (c) => {
    const l = c.map((x) => {
      x /= 255;
      return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
  };
  const contrast = (a, b) => {
    const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m);
    return (x + 0.05) / (y + 0.05);
  };
  const darken = (c, f) => c.map((x) => x * f);

  function paint() {
    if (!scheme) return;
    const s = root.style;
    if (root.dataset.theme === 'light') {
      for (const k of ['--page', '--raised', '--line']) s.removeProperty(k);
      const mist = [0xe4, 0xe7, 0xe3];
      let ink = scheme.accent;
      const reads = (c) => contrast(c, mist) >= 4.6 && contrast(c, [255, 255, 255]) >= 4.6;
      while (!reads(ink) && lum(ink) > 0.01) ink = darken(ink, 0.95);
      s.setProperty('--accent-ink', hex(ink));
      s.setProperty('--on-accent-ink', '#ffffff');
    } else {
      s.setProperty('--page', hex(scheme.background));
      s.setProperty('--raised', hex(scheme.surface));
      s.setProperty('--line', hex(scheme.surfaceHigh));
      s.setProperty('--accent-ink', hex(scheme.accent));
      s.setProperty('--on-accent-ink', hex(scheme.onAccent));
    }
    document.querySelector('meta[name=theme-color]').content =
      getComputedStyle(document.body).backgroundColor;
  }

  // ---- wallpaper
  const worker = new Worker('wallpaper-worker.js');
  const button = document.getElementById('new-wallpaper');
  let pending = false;
  function fail(reason) {
    console.error('wallpaper:', reason);
    button.disabled = true;
  }
  worker.onerror = (e) => fail(e.message);
  worker.onmessage = ({ data }) => {
    pending = false;
    if (data.error) { fail(data.error); return; }
    const c = data.colours, at = (i) => c.slice(i * 3, i * 3 + 3);
    scheme = {
      accent: at(0), onAccent: at(1), background: at(2), surface: at(3), surfaceHigh: at(4),
    };
    ctx.putImageData(new ImageData(data.pixels, data.w, data.h), 0, 0);
    canvas.classList.remove('fade'); void canvas.offsetWidth; canvas.classList.add('fade');
    document.getElementById('seed').textContent = data.seed;
    paint();
  };
  function next() {
    if (pending) return;
    pending = true;
    // the same range the device picks from ("New wallpaper" in Settings)
    const seed = crypto.getRandomValues(new Uint32Array(1))[0] % 1000000;
    worker.postMessage({ seed, w: W, h: H });
  }
  canvas.width = W; canvas.height = H;
  next();
  button.addEventListener('click', next);

  // ---- theme switch (dark unless the visitor chose light)
  const sw = document.getElementById('theme');
  const sync = () => sw.setAttribute('aria-pressed', String(root.dataset.theme !== 'light'));
  sw.addEventListener('click', () => {
    root.dataset.theme = root.dataset.theme === 'light' ? 'dark' : 'light';
    try {
      localStorage.setItem('theme', root.dataset.theme);
    } catch (e) { /* private mode: not remembered */ }
    sync(); paint();
  });
  sync();

  // ---- clock
  function tick() {
    const now = new Date();
    document.getElementById('time').textContent =
      now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
    document.getElementById('date').textContent =
      now.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
    setTimeout(tick, 60000 - (Date.now() % 60000) + 50);
  }
  tick();
})();
