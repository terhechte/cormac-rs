// Sweep a family of fine curves behind the workspace. Render only on resize.
const canvas = document.querySelector('#waves');
function drawWaves() {
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  const scale = Math.min(window.devicePixelRatio || 1, 2);
  canvas.width = w * scale;
  canvas.height = h * scale;
  const ctx = canvas.getContext('2d');
  ctx.scale(scale, scale);
  const color = ctx.createLinearGradient(0, 0, w, 0);
  color.addColorStop(0, '#2564ff');
  color.addColorStop(0.35, '#6d99ff');
  color.addColorStop(0.5, '#b8ccff');
  color.addColorStop(0.65, '#7497ff');
  color.addColorStop(1, '#285af6');
  ctx.strokeStyle = color;
  ctx.lineWidth = w < 700 ? 0.6 : 0.88;
  const count = w < 700 ? 62 : 112;
  for (let i = 0; i < count; i++) {
    const t = i / count;
    ctx.globalAlpha = 0.68 * Math.pow(1 - t, 0.68);
    ctx.beginPath();
    ctx.moveTo(-0.04 * w, (0.29 + 0.48 * t) * h);
    ctx.bezierCurveTo(
      0.12 * w,
      (-0.01 + 0.74 * t) * h,
      0.19 * w,
      (0.56 - 0.13 * t) * h,
      0.44 * w,
      (0.5 + 0.22 * t) * h,
    );
    ctx.bezierCurveTo(
      0.72 * w,
      (0.46 + 0.17 * t) * h,
      0.78 * w,
      (0.01 + 0.81 * t) * h,
      1.04 * w,
      (0.2 + 0.37 * t) * h,
    );
    ctx.stroke();
  }
}
new ResizeObserver(drawWaves).observe(canvas);

const menu = document.querySelector('.menu');
const nav = document.querySelector('nav');
function toggleMenu(open) {
  nav.classList.toggle('open', open);
  menu.setAttribute('aria-expanded', open);
}
menu.addEventListener('click', () => toggleMenu(!nav.classList.contains('open')));
document.addEventListener('click', (event) => {
  if (!menu.contains(event.target)) toggleMenu(false);
});
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && nav.classList.contains('open')) {
    toggleMenu(false);
    menu.focus();
  }
});

const choices = document.querySelectorAll('.choices details');
const shots = document.querySelectorAll('.stage button');
choices.forEach((detail, index) => {
  detail.addEventListener('toggle', () => {
    if (!detail.open) return;
    choices.forEach((other) => {
      if (other !== detail) other.open = false;
    });
    shots.forEach((shot, i) => {
      shot.hidden = index !== i;
    });
  });
});

const bindings = [
  ['Command palette', '⌘ K', 'K'],
  ['New card', '⌘ N', 'N'],
  ['Split side by side', '⇧ ⌘ D', 'Alt D'],
  ['Find files', '⌘ P', 'P'],
  ['Search sessions', '⌘ F', 'F'],
  ['All projects', '⇧ ⌘ .', 'M'],
];
const platforms = document.querySelectorAll('[data-platform]');
function renderKeys(platform) {
  platforms.forEach((button) => button.setAttribute('aria-pressed', button.dataset.platform === platform));
  document.querySelector('#keys').innerHTML = bindings
    .map(([label, mac, pc]) => {
      const keys = platform === 'mac' ? mac : 'Ctrl Shift ' + pc;
      return (
        '<div><dt>' +
        label +
        '</dt><dd>' +
        keys
          .split(' ')
          .map((key) => '<kbd>' + key + '</kbd>')
          .join('') +
        '</dd></div>'
      );
    })
    .join('');
}
platforms.forEach((button) => button.addEventListener('click', () => renderKeys(button.dataset.platform)));
renderKeys('mac');

const dialog = document.querySelector('dialog');
const viewer = dialog.querySelector('.viewer');
const chapters = dialog.querySelector('.chapters');
const title = document.querySelector('#media-title');
const cue = dialog.querySelector('.cue');
const cues = {
  workspace: [
    [0, 'Start with the terminal, agent, and preview.'],
    [1.35, '⌘ ]   Move to the next card.'],
    [4.1, '⇧ ⌘ .   See all projects in the minimap.'],
    [6.45, '1 then A   Jump back to the terminal.'],
    [7.6, '⌘ K   Search the command palette.'],
    [10.8, 'Esc   Return to the workspace.'],
  ],
  agent: [
    [0, 'Review the sample agent’s response.'],
    [1.4, 'Expand a step to see the test command.'],
    [5.8, 'Check which files the agent read and edited.'],
    [10.3, 'Collapse the steps to get back to the conversation.'],
  ],
};
const titles = {
  workspace: 'A tour of the workspace',
  files: 'Browser and Files cards',
  agent: 'Reviewing agent activity',
  minimap: 'All projects at a glance',
  search: 'Prompts from Atlas, Pulse, and Relay',
  atlas: 'Traffic prompts in Atlas',
  pulse: 'Choose a card in Pulse',
  commands: 'Command palette',
};
function showMedia(id, isVideo) {
  title.textContent = titles[id];
  chapters.hidden = cue.hidden = !isVideo;
  const media = document.createElement(isVideo ? 'video' : 'img');
  if (isVideo) {
    chapters.querySelectorAll('button').forEach((button) => {
      button.setAttribute('aria-pressed', button.dataset.video === id);
    });
    cue.textContent = cues[id][0][1];
    media.addEventListener('timeupdate', () => {
      if (!media.isConnected) return;
      const active = cues[id].filter(([start]) => media.currentTime >= start).pop();
      if (active) cue.textContent = active[1];
    });
    media.controls = true;
    media.playsInline = true;
    media.muted = true;
    media.src = 'media/' + id + '.mp4';
    media.setAttribute('aria-label', titles[id] + ' with a sample project, no audio');
    media.addEventListener('ended', () => {
      if (id === 'workspace' && dialog.open && media.isConnected) showMedia('agent', true);
    });
  } else {
    media.src = 'media/' + id + '.webp';
    media.alt = document.querySelector('img[src="media/' + id + '.webp"]').alt || titles[id];
    media.addEventListener('click', (event) => {
      const x = event.offsetX / media.width;
      const y = event.offsetY / media.height;
      media.style.setProperty('--natural', media.naturalWidth + 'px');
      if (media.classList.toggle('full')) {
        viewer.scrollLeft = x * media.width - viewer.clientWidth / 2;
        viewer.scrollTop = y * media.height - viewer.clientHeight / 2;
      }
    });
  }
  viewer.querySelector('video')?.pause();
  viewer.replaceChildren(media);
  if (!dialog.open) dialog.showModal();
  if (isVideo)
    media.play().catch(() => {
      /* Native controls allow manual playback. */
    });
}
document.querySelectorAll('[data-video],[data-image]').forEach((button) => {
  button.addEventListener('click', () =>
    showMedia(button.dataset.video || button.dataset.image, !!button.dataset.video),
  );
});
dialog.querySelector('.close').addEventListener('click', () => dialog.close());
dialog.addEventListener('click', (event) => {
  if (event.target === dialog) dialog.close();
});
dialog.addEventListener('close', () => viewer.replaceChildren());
