'use strict';

// Tauri 2.13 walks the event path. Include nested title/toolbar whitespace,
// while native interactive elements still stop the walk.
class BlurAppBar extends HTMLElement {
  connectedCallback() {
    this.setAttribute('data-tauri-drag-region', 'deep');
  }
}
customElements.define('rg-app-bar', BlurAppBar);

// Keep the dialog in the native top layer until its backdrop has faded too.
// Reading the initial style lets WebKit animate the very first frame.
function presentDialog(dialog) {
  if (dialog.open || dialog.inert) return;
  dialog.classList.add('opening');
  dialog.showModal();
  void getComputedStyle(dialog, '::backdrop').opacity;
  dialog.classList.remove('opening');
}

async function dismissDialog(dialog, afterClose) {
  if (!dialog.open || dialog.inert) return;
  dialog.inert = true;
  const fade = dialog.getAnimations().find(a => a.transitionProperty === 'opacity');
  if (fade) {
    // A change to reduced motion can cancel the transition mid-flight.
    try { await fade.finished; } catch {}
  }
  dialog.inert = false;
  if (!dialog.open) return;
  dialog.close();
  afterClose?.();
}

// Chromium may force a second Escape through a non-cancelable cancel event.
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && document.querySelector('dialog[open][inert]')) event.preventDefault();
}, true);

for (const dialog of document.querySelectorAll('dialog')) {
  dialog.addEventListener('cancel', event => {
    event.preventDefault();
    if (dialog.getAttribute('aria-busy') !== 'true') dismissDialog(dialog);
  });
}

// The preferred width survives small windows. Only a deliberate gesture saves a new value.
function createSidebarResize(grip, compact) {
  const key = 'sidebar.width';
  const root = document.getElementById('workspace');
  const minimum = 176, maximum = 384;
  let preference = null, drag = null, width, limit;
  try {
    const value = Number(localStorage.getItem(key));
    if (Number.isInteger(value) && value >= minimum && value <= maximum) preference = value;
  } catch {}
  function layout(value = preference) {
    limit = Math.max(minimum, Math.min(maximum, innerWidth - 510, Math.floor(innerWidth * 0.42)));
    const initial = Math.round(Math.max(196, Math.min(innerWidth * 0.23, 248)));
    width = Math.min(limit, Math.max(minimum, Math.round(value ?? initial)));
    if (compact.matches) root.style.removeProperty('--sidebar-width');
    else root.style.setProperty('--sidebar-width', width + 'px');
    grip.setAttribute('aria-valuemin', String(minimum));
    grip.setAttribute('aria-valuemax', String(limit));
    grip.setAttribute('aria-valuenow', String(width));
  }
  function save(value) {
    preference = value;
    try {
      if (value === null) localStorage.removeItem(key);
      else localStorage.setItem(key, String(value));
    } catch {}
    layout();
  }
  function finish(accept) {
    if (!drag) return;
    const {id, start} = drag;
    drag = null;
    root.classList.remove('resizingSidebar');
    if (grip.hasPointerCapture(id)) grip.releasePointerCapture(id);
    if (accept && start !== width) save(width);
    else layout();
  }
  grip.addEventListener('pointerdown', e => {
    if (compact.matches || drag || !e.isPrimary || e.button !== 0) return;
    grip.setPointerCapture(e.pointerId);
    drag = {id:e.pointerId, origin:e.clientX, start:width};
    root.classList.add('resizingSidebar');
  });
  grip.addEventListener('pointermove', e => {
    if (e.pointerId === drag?.id) layout(drag.start + e.clientX - drag.origin);
  });
  grip.addEventListener('pointerup', e => {
    if (e.pointerId === drag?.id) finish(true);
  });
  for (const event of ['pointercancel','lostpointercapture']) {
    grip.addEventListener(event, e => { if (e.pointerId === drag?.id) finish(false); });
  }
  grip.addEventListener('dblclick', () => save(null));
  grip.addEventListener('keydown', e => {
    if (e.key === 'Escape' && drag) { finish(false); return; }
    const step = e.shiftKey ? 32 : 8;
    const moves = {ArrowLeft:width-step, ArrowRight:width+step, Home:minimum, End:limit, Enter:null};
    if (!Object.hasOwn(moves, e.key) || e.altKey || e.metaKey || e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    if (moves[e.key] === null) save(null);
    else { layout(moves[e.key]); save(width); }
  });
  window.addEventListener('blur', () => finish(false));
  window.addEventListener('resize', () => { finish(false); layout(); });
  layout();
  return () => finish(false);
}

function projectBaseName(name) {
  return name.replace(/(.*[^.])\.[^.]+$/u, '$1') || name;
}

// This is a display label. Only export history stores it, never the source path.
function createProjectTitle({visibleName, history, fail}) {
  const button = document.getElementById('projectTitle');
  const label = button.querySelector('span');
  const input = document.getElementById('projectInput');
  let original = '', title = null, generation = 0, revision = 0;
  function display() {
    label.textContent = title || projectBaseName(original);
    button.title = '제목 바꾸기\n' + original;
    button.setAttribute('aria-label', label.textContent + ' · 제목 바꾸기');
  }
  function reset(name, saved) {
    generation++;
    input.hidden = true;
    button.hidden = false;
    original = visibleName(name);
    title = visibleName(saved) || null;
    input.value = '';
    display();
  }
  function finish(commit, focus = false) {
    if (input.hidden) return;
    limitTitle();
    const value = visibleName(input.value.replace(/[\u061c\u200e\u200f\u2028-\u2029\u206a-\u206f]/gu, ' '));
    const changed = commit && input.value !== input.defaultValue;
    input.hidden = true;
    button.hidden = false;
    if (focus) button.focus({preventScroll:true});
    if (!changed) return;
    const previous = title;
    title = value && value !== projectBaseName(original) ? value : null;
    display();
    if (title === previous) return;
    const ticket = ++revision, session = generation;
    history.renameCurrent(title).catch(error => {
      if (generation !== session || revision !== ticket) return;
      title = previous;
      display();
      fail('제목을 바꾸지 못했어요.', error);
    });
  }
  button.addEventListener('click', () => {
    input.defaultValue = input.value = Array.from(label.textContent).slice(0,80).join('');
    input.placeholder = projectBaseName(original);
    button.hidden = true;
    input.hidden = false;
    input.focus({preventScroll:true});
    input.select();
  });
  // UTF-16 maxlength alone would count non-BMP characters twice.
  function limitTitle() {
    if (input.value.length > 80) input.value = Array.from(input.value).slice(0,80).join('');
  }
  input.addEventListener('input', e => { if (!e.isComposing) limitTitle(); });
  input.addEventListener('compositionend', limitTitle);
  input.addEventListener('blur', () => finish(true));
  input.addEventListener('keydown', e => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Enter' || e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      finish(e.key === 'Enter', true);
    }
  });
  return {reset, commit:() => finish(true), text:() => label.textContent, value:() => title,
    setBusy(busy){button.disabled = busy;}};
}
