// Applies the theme used last time before the page is drawn, so the dark theme does not
// flash light while the settings load. The saved settings still decide (applyAppearance).
try {
  if (localStorage.getItem("mdict-theme") === "dark") document.documentElement.dataset.theme = "dark";
  const color = localStorage.getItem("mdict-color");
  if (/^[a-z]+$/.test(color ?? "")) document.documentElement.dataset.color = color;
} catch {}
