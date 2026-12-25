(function () {
  var mode = 'light';
  try { var raw = localStorage.getItem('whorl.theme'); if (raw === 'light' || raw === 'dark' || raw === 'system') mode = raw; } catch (e) {}
  var dark = mode === 'dark' || (mode === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
  document.documentElement.classList.toggle('dark', dark);
  document.documentElement.style.colorScheme = dark ? 'dark' : 'light';
})();
