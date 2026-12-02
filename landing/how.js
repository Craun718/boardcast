/* The "How it works" figures; written by scripts/site-how.py. */
(() => {
  const fig = document.querySelector('[data-relay]'); if (!fig) return;
  const D = JSON.parse(fig.querySelector('script[type="application/json"]').textContent);
  const stops = [...fig.querySelectorAll('.stop')], nodes = [...fig.querySelectorAll('.nd')];
  const vigs = stops.map(s => s.querySelector('.vig'));
  const tok = fig.querySelector('.tok'), ghost = fig.querySelector('.ghost'), capPath = fig.querySelector('.lane.cap');
  const lanes = [...fig.querySelectorAll('.lane')], labels = [...fig.querySelectorAll('.lane-l')];
  const panel = fig.querySelector('.panel-in'), btn = fig.querySelector('.ctl');
  const still = { matches: matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.classList.contains('still') };
  const X = i => 100 + 200 * i, cl = v => Math.max(0, Math.min(1, v));
  const ease = v => v < .5 ? 2 * v * v : 1 - (-2 * v + 2) ** 2 / 2;
  const capLen = capPath.getTotalLength();
  let t = D.end, playing = !still.matches, seen = false, pick = null, shown = null, last = 0;

  // Where the token is at story time t: on a stop during its window, gliding between windows.
  function tokenX(t) {
    const S = D.stages;
    if (t <= S[0][1]) return X(0) - 40 * (1 - cl(t / S[0][1]));
    for (let i = 0; i < S.length; i++) {
      if (t <= S[i][2]) return X(i);
      if (i + 1 < S.length && t < S[i + 1][1]) return X(i) + 200 * ease((t - S[i][2]) / (S[i + 1][1] - S[i][2]));
    }
    return X(S.length - 1);
  }
  function active(t) { let a = -1; D.stages.forEach((s, i) => { if (t >= s[1] - .25) a = i; }); return a; }

  function show(key) {
    if (key === shown) return; shown = key;
    const src = fig.querySelector(`.stop .h-more[data-d="${key}"]`);
    panel.innerHTML = src ? src.innerHTML : '';
    panel.style.animation = 'none'; panel.offsetWidth; panel.style.animation = '';
  }

  function draw() {
    fig.style.setProperty('--t', t.toFixed(3));
    const x = tokenX(t), a = active(t);
    tok.setAttribute('transform', `translate(${x.toFixed(1)} 44)`);
    fig.style.setProperty('--x', cl((x - 56) / 1094).toFixed(4));
    stops.forEach((s, i) => {
      const [, A, B] = D.stages[i];
      vigs[i].style.setProperty('--k', cl((t - A) / (B - A)).toFixed(3));
      const on = i === a && t < D.stages[i][2] + .3, done = t > B;
      s.classList.toggle('on', on); s.classList.toggle('done', done && !on);
      nodes[i].classList.toggle('on', on); nodes[i].classList.toggle('done', done || on);
    });
    // The grey draft runs ahead on the caption line while the sentence is still being spoken.
    const g = cl((t - D.ghost[0]) / (D.ghost[1] - D.ghost[0]));
    const p = capPath.getPointAtLength(ease(g) * capLen);
    ghost.setAttribute('transform', `translate(${p.x.toFixed(1)} ${p.y.toFixed(1)})`);
    ghost.style.opacity = t > D.ghost[0] && t < D.stages[4][1] + .4 ? 1 : 0;
    for (const l of lanes) {
      const w = D.lanes[l.dataset.d];
      l.classList.toggle('live', l.classList.contains('flow') && t > w[0] && t < w[1]);
    }
    if (!pick) show(a < 0 ? D.stages[0][0] : D.stages[a][0]);
  }

  function frame(now) {
    const dt = Math.min(.05, (now - last) / 1000); last = now;
    if (playing && seen && !pick) { t += dt; if (t > D.cycle) t = 0; draw(); }
    if (seen) requestAnimationFrame(frame); else last = 0;
  }

  // Pointing at a stop moves the sentence there and holds it; leaving lets it run on.
  function choose(key, el) {
    pick = key; fig.classList.add('pick');
    stops.forEach(s => s.classList.toggle('pk', s.dataset.d === key || s.dataset.lane === key));
    lanes.forEach(l => l.classList.toggle('pk', l.dataset.d === key));
    labels.forEach(l => l.classList.toggle('lit', l.dataset.d === key));
    const i = D.stages.findIndex(s => s[0] === key);
    if (i >= 0) t = D.stages[i][2] - .02; else t = D.lanes[key][2];
    shown = null; show(key); draw();
  }
  function release() { pick = null; fig.classList.remove('pick'); fig.querySelectorAll('.pk,.lit').forEach(e => e.classList.remove('pk', 'lit')); }
  for (const s of stops) {
    s.addEventListener('pointerenter', e => e.pointerType === 'mouse' && choose(s.dataset.d));
    s.addEventListener('pointerleave', e => e.pointerType === 'mouse' && release());
    const b = s.querySelector('.stop-b');
    b.addEventListener('focus', () => choose(s.dataset.d)); b.addEventListener('blur', release);
    s.addEventListener('click', () => {
      if (matchMedia('(max-width: 860px)').matches) { const o = s.classList.toggle('open'); b.setAttribute('aria-expanded', String(o)); }
      else choose(s.dataset.d);
    });
  }
  for (const l of labels) {
    l.addEventListener('pointerenter', () => choose(l.dataset.d)); l.addEventListener('pointerleave', release);
    l.addEventListener('focus', () => choose(l.dataset.d)); l.addEventListener('blur', release);
    l.addEventListener('keydown', e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); choose(l.dataset.d); } });
  }
  btn.addEventListener('click', () => { playing = !playing; fig.classList.toggle('paused', !playing); btn.setAttribute('aria-pressed', String(!playing)); btn.querySelector('span').textContent = playing ? 'Pause' : 'Play'; });

  new IntersectionObserver(es => { const was = seen; seen = es[0].isIntersecting; if (seen && !was) requestAnimationFrame(n => { last = n; frame(n); }); }, { threshold: .25 }).observe(fig);
  document.addEventListener('visibilitychange', () => { if (document.hidden) seen = false; });
  if (still.matches) { playing = false; fig.classList.add('paused'); } else t = 0;
  draw(); requestAnimationFrame(n => { last = n; frame(n); });
})();
(() => {
  const fig = document.querySelector('[data-score]'); if (!fig) return;
  const D = JSON.parse(fig.querySelector('script[type="application/json"]').textContent);
  const rows = [...fig.querySelectorAll('.row')], story = [...fig.querySelectorAll('.story li')];
  const scrub = fig.querySelector('.scrub'), btn = fig.querySelector('.ctl'), read = fig.querySelector('.tread');
  const pickIn = fig.querySelector('.pick-in');
  const still = { matches: matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.classList.contains('still') };
  // Which row is busy at time t: lights its icon as the playhead passes.
  const busy = { listen: [.2, 3], cut: [3, 3.6], who: [.2, 3], captions: [1.1, 3.72], read: [3.45, 3.72], name: [3.55, 3.8], draw: [3.72, 6] };
  let t = D.end, playing = !still.matches, seen = false, pick = null, hold = 0, last = 0, dragging = false;

  function draw() {
    fig.style.setProperty('--t', t.toFixed(3));
    scrub.value = t; scrub.setAttribute('aria-valuetext', t.toFixed(1) + ' seconds'); read.textContent = t.toFixed(1);
    rows.forEach(r => { const w = busy[r.dataset.d]; r.classList.toggle('on', t >= w[0] && t <= w[1] + .1); });
    let c = 0; story.forEach((s, i) => { if (t >= +s.dataset.at) c = i; });
    story.forEach((s, i) => s.classList.toggle('cur', i === c));
  }
  function frame(now) {
    const dt = Math.min(.05, (now - last) / 1000); last = now;
    if (playing && seen && !pick && !dragging) {
      if (t >= D.T) { hold += dt; if (hold > D.hold) { t = 0; hold = 0; draw(); } }
      else { t = Math.min(D.T, t + dt * D.speed); draw(); }
    }
    if (seen) requestAnimationFrame(frame); else last = 0;
  }
  function choose(key) {
    pick = key; fig.classList.add('pick');
    rows.forEach(r => r.classList.toggle('pk', r.dataset.d === key));
    const src = fig.querySelector(`.row .h-more[data-d="${key}"]`);
    pickIn.innerHTML = src.innerHTML; pickIn.style.animation = 'none'; pickIn.offsetWidth; pickIn.style.animation = '';
    t = D.seek[key]; hold = 0; draw();
  }
  function release() { pick = null; fig.classList.remove('pick'); rows.forEach(r => r.classList.remove('pk')); }
  for (const r of rows) {
    const b = r.querySelector('.lab');
    r.addEventListener('pointerenter', e => e.pointerType === 'mouse' && choose(r.dataset.d));
    r.addEventListener('pointerleave', e => e.pointerType === 'mouse' && release());
    b.addEventListener('focus', () => choose(r.dataset.d)); b.addEventListener('blur', release);
    b.addEventListener('click', () => pick === r.dataset.d && !matchMedia('(hover: hover)').matches ? release() : choose(r.dataset.d));
  }
  scrub.addEventListener('input', () => { t = +scrub.value; hold = 0; draw(); });
  scrub.addEventListener('pointerdown', () => { dragging = true; });
  addEventListener('pointerup', () => { dragging = false; });
  scrub.addEventListener('focus', () => { dragging = true; }); scrub.addEventListener('blur', () => { dragging = false; });
  btn.addEventListener('click', () => { playing = !playing; if (playing && t >= D.T) { t = 0; hold = 0; }
    fig.classList.toggle('paused', !playing); btn.setAttribute('aria-pressed', String(!playing)); btn.querySelector('span').textContent = playing ? 'Pause' : 'Play'; });
  new IntersectionObserver(es => { const was = seen; seen = es[0].isIntersecting; if (seen && !was) requestAnimationFrame(n => { last = n; frame(n); }); }, { threshold: .25 }).observe(fig);
  document.addEventListener('visibilitychange', () => { if (document.hidden) seen = false; });
  if (still.matches) { playing = false; fig.classList.add('paused'); } else t = 0;
  draw(); requestAnimationFrame(n => { last = n; frame(n); });
})();
