(() => {
  const system = matchMedia('(prefers-color-scheme: dark)');
  let mode = 'auto';
  try {
    const stored = localStorage.getItem('ninix-theme');
    if (stored === 'dark' || stored === 'light') mode = stored;
  } catch {}
  function paint() {
    document.documentElement.dataset.theme = mode === 'auto' ? (system.matches ? 'dark' : 'light') : mode;
  }
  paint();
  system.addEventListener('change', paint);
  document.addEventListener('DOMContentLoaded', () => {
    const picker = document.querySelector('#theme');
    picker.value = mode;
    picker.addEventListener('change', () => {
      mode = picker.value;
      paint();
      try { localStorage.setItem('ninix-theme', mode); } catch {}
    });
  });
})();
