async function loadReleaseDownloads() {
  const response = await fetch('https://api.github.com/repos/ambyte/flexypad/releases/latest');
  if (!response.ok) return;

  const release = await response.json();
  for (const link of document.querySelectorAll('[data-package]')) {
    const asset = release.assets.find(file => file.name.endsWith(link.dataset.package));
    if (asset) {
      link.href = asset.browser_download_url;
      link.querySelector('span').textContent = '↓';
    }
  }
}

// Static links still open the latest release if GitHub is unreachable or rate-limited.
loadReleaseDownloads().catch(() => {});
