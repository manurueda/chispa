// Shows what the nearest mark is. The tables have the same without it.
const tip = document.createElement('div');
tip.className = 'tip';
tip.hidden = true;
document.body.append(tip);
for (const plot of document.querySelectorAll('.plot')) {
  const marks = [...plot.querySelectorAll('[data-tip]')];
  let shown = null;
  const show = mark => {
    if (shown === mark) return;
    shown?.classList.remove('near');
    mark?.classList.add('near');
    shown = mark;
    tip.hidden = !mark;
    tip.replaceChildren(...(mark?.dataset.tip.split('\n') ?? []).map(text => {
      const line = document.createElement('div');
      line.textContent = text;
      return line;
    }));
  };
  plot.addEventListener('pointerleave', () => show(null));
  plot.addEventListener('pointermove', event => {
    let [nearest, least] = [null, 24];
    for (const mark of marks) {
      const box = mark.getBoundingClientRect();
      const away = Math.hypot(box.x + box.width / 2 - event.clientX, box.y + box.height / 2 - event.clientY);
      if (away < least) [nearest, least] = [mark, away];
    }
    show(nearest);
    const right = event.clientX + 14 + tip.offsetWidth < innerWidth;
    tip.style.left = `${right ? event.clientX + 14 : event.clientX - 14 - tip.offsetWidth}px`;
    tip.style.top = `${Math.min(event.clientY + 14, innerHeight - tip.offsetHeight - 8)}px`;
  });
}
