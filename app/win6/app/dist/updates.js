'use strict';

function createUpdates(tauri, idleEditor) {
  const el = id => document.getElementById(id);
  const check = el('autoCheck'), automatic = el('autoInstall');
  const action = el('updateAction'), badge = el('updateBadge'), status = el('updateStatus');
  const dialog = el('updateDialog'), hint = el('updateHint'), bar = el('updateBar');
  const later = el('updateLater'), install = el('installUpdate');
  const invoke = (cmd, params) => tauri.core.invoke(cmd, params);
  let next = null, checking = false, installing = false, countdown;
  let touched = false, generation = 0;
  const interacted = () => { touched = true; };
  for (const type of ['pointerdown', 'keydown', 'wheel', 'drop']) {
    window.addEventListener(type, interacted, {once: true, capture: true, passive: true});
  }
  try {
    check.checked = localStorage.getItem('updates.check') !== 'off';
    automatic.checked = localStorage.getItem('updates.install') === 'on';
  } catch {}
  const about = document.querySelector('.about');
  el('installedVersion').textContent = about.textContent.replace(' Preview', '');
  if (tauri.app?.getVersion) {
    tauri.app.getVersion().then(version => {
      el('installedVersion').textContent = 'blur ' + version;
      about.textContent = 'blur ' + version + ' Preview';
    }).catch(() => {});
  }
  el('autoInstallRow').hidden = !check.checked;

  function render(message = '', error = false) {
    status.textContent = message;
    status.hidden = !message;
    status.classList.toggle('issue', error);
    badge.hidden = !next;
    action.disabled = checking || installing;
    action.textContent = checking ? '확인 중…' : next ? '업데이트' : error ? '다시 확인' : '업데이트 확인';
    action.className = next ? 'primary' : 'secondary';
  }

  function untouched() {
    return !touched && idleEditor() && !document.hidden && !document.querySelector('dialog[open]');
  }
  async function checkNow(startup = false) {
    if (checking || installing || dialog.open) return;
    const id = ++generation;
    checking = true;
    render();
    try {
      const version = await invoke('check_update');
      if (id !== generation) return;
      next = version;
      checking = false;
      render(next ? next + ' 버전이 나왔어요.' : '최신 버전을 쓰고 있어요.');
      if (next && startup && automatic.checked && untouched()) {
        const running = await invoke('obs_running').catch(() => null);
        if (id === generation && running === false && untouched()) offerUpdate(true);
      }
    } catch (error) {
      if (id !== generation) return;
      checking = false;
      render(String(error?.message || error), true);
    }
  }

  function preferences() {
    el('autoInstallRow').hidden = !check.checked;
    if (!check.checked) automatic.checked = false;
    try {
      localStorage.setItem('updates.check', check.checked ? 'on' : 'off');
      localStorage.setItem('updates.install', automatic.checked ? 'on' : 'off');
    } catch {
      render('업데이트 설정을 저장하지 못했어요.', true);
      return;
    }
    if (!check.checked) {
      ++generation;
      checking = false;
      next = null;
      render();
    } else if (!next) checkNow();
  }
  check.onchange = automatic.onchange = preferences;
  action.onclick = () => next ? offerUpdate(false) : checkNow();
  el('settings').addEventListener('click', () => {
    if (next) el('updateSettings').scrollIntoView({block:'nearest'});
  });

  function offerUpdate(auto) {
    if (installing || !next || document.querySelector('dialog[open]')) return;
    el('updateHeading').textContent = 'blur ' + next + ' 버전으로 업데이트할까요?';
    hint.textContent = '새 버전을 설치하면 blur가 다시 열려요. OBS 필터는 설정에서 따로 업데이트할 수 있어요.';
    bar.removeAttribute('value');
    bar.hidden = true;
    install.hidden = later.hidden = false;
    later.textContent = '나중에';
    presentDialog(dialog);
    if (!auto) return;
    let seconds = 8;
    const tick = () => {
      if (!dialog.open || dialog.inert || document.hidden || !idleEditor()) {
        clearInterval(countdown);
        if (dialog.open) dismissDialog(dialog);
      } else if (seconds <= 0) {
        apply(true);
      } else {
        hint.textContent = seconds-- + '초 뒤 새 버전을 설치하고 blur를 다시 열어요.';
      }
    };
    countdown = setInterval(tick, 1000);
    tick();
  }
  later.onclick = () => { clearInterval(countdown); dismissDialog(dialog); };
  dialog.addEventListener('close', () => clearInterval(countdown));
  dialog.addEventListener('keydown', event => {
    if (installing && event.key === 'Escape') event.preventDefault();
  });
  install.onclick = () => apply(false);
  async function apply(auto) {
    if (installing || dialog.inert || !dialog.open || !next) return;
    clearInterval(countdown);
    installing = true;
    dialog.setAttribute('aria-busy', 'true');
    install.hidden = later.hidden = true;
    bar.hidden = false;
    el('updateHeading').textContent = 'blur 업데이트 중';
    hint.textContent = '설치 파일을 받고 있어요.';
    try {
      await invoke('install_update', {version:next, automatic:auto});
      // A successful installation exits this process on both supported platforms.
    } catch (error) {
      installing = false;
      dialog.removeAttribute('aria-busy');
      bar.hidden = true;
      next = null;
      el('updateHeading').textContent = '업데이트를 마치지 못했어요';
      hint.textContent = String(error?.message || error);
      later.textContent = '닫기';
      later.hidden = false;
      later.focus();
      render(hint.textContent, true);
    }
  }
  tauri.event.listen('update-progress', ({payload}) => {
    if (!installing) return;
    if (typeof payload === 'number') {
      bar.value = payload;
      hint.textContent = '설치 파일을 받고 있어요. ' + payload + '%';
    } else {
      bar.removeAttribute('value');
      hint.textContent = payload === 'verifying' ? '설치 파일의 서명을 확인하고 있어요.' : '설치를 마치면 blur가 다시 열려요.';
    }
  }).catch(() => {}); // Progress is optional. Installation errors come from invoke.
  if (check.checked) checkNow(true);
  setInterval(() => {
    if (check.checked && !document.hidden && !next) checkNow();
  }, 24 * 60 * 60 * 1000);
}
