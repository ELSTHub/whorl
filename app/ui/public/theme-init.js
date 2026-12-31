(function () {
  var theme = 'light';
  try {
    var raw = localStorage.getItem('whorl.v01.theme');
    var allowed = ['light', 'glacier-slate', 'birch-paper', 'dark', 'deep-reef', 'midnight-pine', 'volcanic-basalt', 'high-contrast-light', 'high-contrast-dark'];
    if (raw && allowed.indexOf(raw) !== -1) theme = raw;
  } catch (e) {}
  document.documentElement.setAttribute('data-v01-theme', theme);
  document.documentElement.style.colorScheme =
    (theme === 'dark' || theme === 'high-contrast-dark' || theme === 'deep-reef' || theme === 'midnight-pine' || theme === 'volcanic-basalt') ? 'dark' : 'light';
})();
