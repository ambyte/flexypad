const lightbox = document.querySelector('.lightbox');

if (typeof lightbox.showModal === 'function') {
  const shots = [...document.querySelectorAll('[data-shot]')];
  const title = lightbox.querySelector('h2');
  const count = lightbox.querySelector('.lightbox-count');
  const original = lightbox.querySelector('.lightbox-footer a');
  const image = new Image();
  lightbox.querySelector('.lightbox-image').append(image);

  let current = 0;
  let trigger;

  function showShot(index) {
    current = (index + shots.length) % shots.length;
    const shot = shots[current];
    const thumbnail = shot.querySelector('img');
    title.textContent = shot.closest('figure').querySelector('figcaption span')?.textContent ?? 'FlexyPad overview';
    image.alt = thumbnail.alt;
    image.width = thumbnail.width;
    image.height = thumbnail.height;
    image.src = shot.href;
    original.href = shot.href;
    count.textContent = `${current + 1} / ${shots.length}`;
  }

  for (const [index, shot] of shots.entries()) {
    shot.setAttribute('aria-haspopup', 'dialog');
    shot.addEventListener('click', (event) => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      trigger = shot;
      showShot(index);
      lightbox.showModal();
    });
  }

  for (const button of lightbox.querySelectorAll('[data-step]')) {
    button.addEventListener('click', () => showShot(current + Number(button.dataset.step)));
  }

  lightbox.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      event.preventDefault();
      showShot(current + (event.key === 'ArrowLeft' ? -1 : 1));
    }
  });

  lightbox.addEventListener('close', () => trigger?.focus());
}
