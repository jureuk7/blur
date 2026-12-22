'use strict';

// In a native webview a programmatic focus() can paint a keyboard ring on a
// completely different control after a click, including after an IPC reply.
const focusAfterNavigation = (() => {
  const root = document.documentElement;
  document.addEventListener('pointerdown', () => {
    root.dataset.input = 'pointer';
  }, true);
  document.addEventListener('keydown', event => {
    if (!['Shift', 'Alt', 'Control', 'Meta'].includes(event.key)) {
      root.dataset.input = 'keyboard';
    }
  }, true);
  return target => {
    if (root.dataset.input !== 'pointer') target.focus({preventScroll:true});
  };
})();
