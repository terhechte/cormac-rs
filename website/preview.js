// The workspace, minimap and search panel share a clock so a jump or pause
// preserves the exact card position, selection and query on screen.
function setupPreview() {
  const panel = document.querySelector('.showcase');
  // Keep the static screenshot when an older stylesheet is still cached.
  const layers = panel.querySelector('.preview-layers');
  if (getComputedStyle(layers).position !== 'absolute') return;
  const controls = document.querySelector('.scenes');
  const buttons = controls.querySelectorAll('[data-scene]');
  const playback = controls.querySelector('.playback');
  const caption = document.querySelector('#preview-copy');
  const modal = document.querySelector('dialog');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const duration = 17;
  const scenes = [
    {
      start: 0,
      still: 0,
      text: 'Slide from your terminal to the project files without losing sight of the preview.',
    },
    {
      start: 5,
      still: 7.7,
      text: 'Press 1 then B in the minimap to jump straight to the coding agent in Pulse.',
    },
    {
      start: 10,
      still: 12,
      text: 'Search “traffic” across Pulse, Atlas, and Relay. Add project:Atlas to narrow the results.',
    },
  ];
  const zoomFrames = [
    [0, 'workspace'],
    [2.8, 'files'],
    [5, 'minimap'],
    [6.6, 'pulse'],
    [9, 'workspace'],
    [10, 'search'],
    [14.65, 'atlas'],
    [16.8, 'workspace'],
  ];
  const animations = [];
  function animate(selector, property, frames) {
    const keyframes = frames.map(([time, value, easing = 'ease-in-out']) => ({
      offset: time / duration,
      [property]: value,
      easing,
    }));
    const element = typeof selector === 'string' ? panel.querySelector(selector) : selector;
    const animation = element.animate(keyframes, {
      duration: duration * 1000,
      iterations: Infinity,
    });
    animation.pause();
    animations.push(animation);
  }

  const home = 'translateX(0)';
  const files = 'translateX(-38.79%)';
  animate('.track', 'transform', [
    [0, home],
    [2.4, home, 'cubic-bezier(.22,.75,.22,1)'],
    [3.15, files],
    [8.6, files],
    [9.18, home],
    [duration, home],
  ]);
  function popup(selector, start, end) {
    animate(selector, 'opacity', [
      [start, 0],
      [start + 0.25, 1],
      [end - 0.25, 1],
      [end, 0],
    ]);
    animate(selector, 'transform', [
      [start, 'scale(.94)'],
      [start + 0.32, 'scale(1)'],
      [end - 0.25, 'scale(1)'],
      [end, 'scale(.97)'],
    ]);
  }
  popup('.map', 5, 8.95);
  popup('.search', 10, 16.8);
  animate('.shade', 'opacity', [
    [5, 0],
    [5.25, 1],
    [8.65, 1],
    [9, 0],
    [10, 0],
    [10.25, 1],
    [16.5, 1],
    [16.8, 0],
  ]);
  animate('.selected-project', 'opacity', [
    [6.5, 0],
    [6.65, 1],
    [9, 1],
  ]);
  animate('.target-card', 'opacity', [
    [7.5, 0],
    [7.65, 1],
    [9, 1],
  ]);

  // Reveal the recorded query one word at a time, then collapse the result list.
  animate('.typing', 'transform', [
    [10.45, 'scaleX(1)', 'steps(7)'],
    [11.1, 'scaleX(.68)'],
    [13.35, 'scaleX(.68)', 'steps(14)'],
    [14.55, 'scaleX(0)'],
    [16.85, 'scaleX(0)'],
  ]);
  animate('.filtered', 'opacity', [
    [13.32, 0],
    [13.35, 1],
    [16.85, 1],
  ]);
  animate('.filtered', 'clipPath', [
    [14.55, 'inset(0 0 42%)'],
    [14.8, 'inset(0)'],
    [16.85, 'inset(0)'],
  ]);
  animate('.search', 'clipPath', [
    [10, 'inset(0 0 56%)'],
    [11.05, 'inset(0 0 56%)'],
    [11.27, 'inset(0)'],
    [14.55, 'inset(0)'],
    [14.8, 'inset(0 0 31.7%)'],
    [16.85, 'inset(0 0 31.7%)'],
  ]);

  buttons.forEach((button, index) => {
    const progress = document.createElement('span');
    button.append(progress);
    animate(progress, 'transform', [
      [scenes[index].start, 'scaleX(0)', 'linear'],
      [scenes[index + 1]?.start ?? duration, 'scaleX(1)'],
    ]);
  });

  let paused = reduced.matches;
  let visible = false;
  let timer;
  let current = -1;
  function paint() {
    const time = (animations[0].currentTime / 1000) % duration;
    const index = scenes.findLastIndex((scene) => time >= scene.start);
    const scene = scenes[index];
    if (current !== index) {
      current = index;
      buttons.forEach((button, i) => button.setAttribute('aria-pressed', i === index));
      caption.textContent = scene.text;
    }
    // The browser animates each layer. Only wake up when the zoom target
    // or the chapter changes, including when a chapter is selected manually.
    const [, image] = zoomFrames.findLast(([start]) => time >= start);
    panel.dataset.image = image;
    if (running()) {
      const next = zoomFrames.find(([start]) => start > time)?.[0] ?? duration;
      timer = setTimeout(paint, (next - time) * 1000 + 20);
    }
  }
  function running() {
    return visible && !paused && !document.hidden && !modal.open;
  }
  function updatePlayback() {
    clearTimeout(timer);
    for (const animation of animations) running() ? animation.play() : animation.pause();
    playback.setAttribute('aria-label', paused ? 'Play animation' : 'Pause animation');
    playback.querySelector('use').setAttribute('href', paused ? '#play' : '#pause');
    paint();
  }
  buttons.forEach((button, i) =>
    button.addEventListener('click', () => {
      const scene = scenes[i];
      for (const animation of animations) animation.currentTime = (paused ? scene.still : scene.start) * 1000;
      updatePlayback();
    }),
  );
  playback.addEventListener('click', () => {
    paused = !paused;
    updatePlayback();
  });
  reduced.addEventListener('change', () => {
    paused = reduced.matches;
    updatePlayback();
  });
  document.addEventListener('visibilitychange', updatePlayback);
  new MutationObserver(updatePlayback).observe(modal, { attributes: true, attributeFilter: ['open'] });
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    updatePlayback();
  }).observe(panel);
  layers.hidden = controls.hidden = caption.hidden = false;
  updatePlayback();
}
setupPreview();
