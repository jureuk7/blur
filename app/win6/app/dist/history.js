'use strict';

function createHistory({tauri, mac, visibleName, onOpen, onNew, onCompare, onError}) {
  const byId = id => document.getElementById(id);
  const sidebar = byId('sidebar'), toggle = byId('historyToggle'), shade = byId('historyShade');
  const search = byId('historySearch'), list = byId('historyList'), empty = byId('historyEmpty');
  const clear = byId('historyClear'), confirm = byId('clearDialog'), menu = byId('historyMenu');
  const clearRecent=byId('clearRecent');
  const targets=document.querySelectorAll('#editorPanel,#workspace .toolbar');
  const compact = matchMedia('(max-width: 619px)');
  const cancelResize = createSidebarResize(byId('sidebarGrip'), compact);
  const invoke = (cmd, args) => tauri.core.invoke(cmd, args);
  let rows = [], currentId = '', loadError = '', rev = 0, savedScroll = 0;
  let busy = false, changing = false, expanded = true, menuButton = null, menuItem = null;
  try { expanded = localStorage.getItem('sidebar') !== 'hidden'; } catch {}
  byId('revealLabel').textContent = mac ? 'Finder에서 보기' : '탐색기에서 보기';

  function hideMenu(focus = false) {
    menu.hidden = true;
    menuButton?.setAttribute('aria-expanded', 'false');
    if (focus) menuButton?.focus();
    menuButton = menuItem = null;
  }
  function setOpen(open, preserve = false) {
    hideMenu();
    if (!open && !sidebar.hidden) savedScroll = list.scrollTop;
    if (!open) cancelResize();
    sidebar.hidden = !open;
    toggle.setAttribute('aria-expanded', String(open));
    toggle.title = open ? '사이드바 닫기' : '사이드바 열기';
    toggle.setAttribute('aria-label', toggle.title);
    const modal = open && compact.matches;
    shade.hidden = !modal;
    for(const target of targets)target.inert=modal;
    if (!open && !preserve) {
      search.value = '';
      savedScroll = 0;
    }
    if (open) {
      draw();
      list.scrollTop = savedScroll;
    }
  }
  // Visiting settings should never change the user's sidebar preference.
  function setEditorVisible(visible) {
    toggle.hidden = !visible;
    setOpen(visible && !compact.matches && expanded, true);
  }
  function closeDrawer() {
    if (!shade.hidden) { setOpen(false); focusAfterNavigation(toggle); }
  }
  function setBusy(next) {
    busy = next;
    if (busy) hideMenu();
    byId('newFile').disabled = busy;
    clearRecent.disabled = clear.disabled = busy || changing || (!rows.length && !loadError);
    for (const b of list.querySelectorAll('button')) b.disabled = busy || changing;
  }
  function more(item, button) {
    const closing = button === menuButton;
    hideMenu();
    if (closing || busy || changing) return;
    menuItem = item;
    menuButton = button;
    menu.hidden = false;
    const rect = button.getBoundingClientRect();
    menu.style.left = Math.min(innerWidth - menu.offsetWidth - 8, rect.left - 4) + 'px';
    menu.style.top = Math.min(innerHeight - menu.offsetHeight - 8, rect.bottom + 3) + 'px';
    button.setAttribute('aria-expanded', 'true');
    focusAfterNavigation(menu.querySelector('button'));
  }
  function icon(symbol) {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg'), use = document.createElementNS(ns, 'use');
    svg.setAttribute('aria-hidden', 'true');
    use.setAttribute('href', '#' + symbol);
    svg.append(use);
    return svg;
  }
  function describe(time) {
    const d = new Date(time), now = new Date();
    if (!Number.isFinite(d.getTime())) return '';
    const two = n => String(n).padStart(2, '0');
    const hour = two(d.getHours()) + ':' + two(d.getMinutes());
    if (d.toDateString() === now.toDateString()) return hour;
    const year = now.getFullYear() === d.getFullYear() ? '' : d.getFullYear() + '.';
    return year + (d.getMonth() + 1) + '.' + d.getDate() + ' ' + hour;
  }
  function entry(item) {
    const row = document.createElement('div');
    row.className = 'historyEntry';
    row.dataset.id = item.id;
    const open = document.createElement('button');
    open.className = 'historyOpen';
    const text = document.createElement('span'), name = document.createElement('strong'), info = document.createElement('small');
    const label = visibleName(item.projectTitle) || projectBaseName(visibleName(item.name));
    name.textContent = label;
    info.textContent = [item.format.toUpperCase(), describe(item.savedAt)].filter(Boolean).join(' · ');
    text.append(name, info);
    open.append(icon(['mkv','mp4','mov'].includes(item.format) ? 'film' : 'music'), text);
    open.title = [item.projectTitle, item.name, item.output].filter(Boolean).map(visibleName).join('\n');
    open.setAttribute('aria-current', String(item.id === currentId));
    open.addEventListener('click', () => { closeDrawer(); onOpen(item); });
    const action = document.createElement('button');
    action.className = 'historyMore icon';
    action.append(icon('more'));
    action.setAttribute('aria-label', label + ' 더보기');
    action.setAttribute('aria-controls', 'historyMenu');
    action.setAttribute('aria-expanded', 'false');
    action.addEventListener('click', () => more(item, action));
    row.append(open, action);
    return row;
  }
  const fold = value => visibleName(value).normalize('NFC').toLocaleLowerCase();
  function draw() {
    hideMenu();
    const term = fold(search.value.trim());
    const hits = rows.filter(x => !term || fold(x.projectTitle).includes(term) || fold(x.name).includes(term) || fold(x.output).includes(term));
    list.replaceChildren(...hits.map(entry));
    empty.hidden = !!hits.length;
    empty.textContent = loadError || (term ? '일치하는 작업이 없어요.' : '아직 저장한 작업이 없어요.');
    setBusy(busy);
  }
  function select(id = '') {
    currentId = id;
    for (const r of list.children) r.firstElementChild.setAttribute('aria-current', String(r.dataset.id === id));
  }
  let pendingRename = Promise.resolve();
  function renameCurrent(projectTitle) {
    const id = currentId;
    if (!id) return Promise.resolve();
    const request = ++rev;
    const promise = pendingRename.then(() => invoke('history_rename', {id, projectTitle})).then(result => {
      if (request !== rev) return;
      rows = result;
      draw();
    });
    pendingRename = promise.catch(() => {});
    return promise;
  }
  async function refresh(savedOutput) {
    const request = ++rev;
    list.setAttribute('aria-busy', 'true');
    try {
      await pendingRename;
      const result = await invoke('history_list');
      if (request !== rev) return;
      rows = result;
      loadError = '';
      if (savedOutput) {
        search.value = '';
        currentId = rows.find(r => visibleName(r.output) === savedOutput)?.id || '';
        list.scrollTop = 0;
      }
    } catch (error) {
      if (request !== rev) return;
      rows = [];
      loadError = String(error?.message || error);
    } finally {
      if (request === rev) list.removeAttribute('aria-busy');
    }
    draw();
  }
  async function act(cmd, item) {
    if (busy || changing) return;
    hideMenu();
    changing = true;
    const request = ++rev;
    list.setAttribute('aria-busy', 'true');
    setBusy(busy);
    try {
      await pendingRename;
      const result = await invoke(cmd, item ? {id:item.id} : undefined);
      if (request !== rev || cmd === 'history_reveal' || cmd === 'history_open') return;
      rows = result;
      if (!rows.some(r => r.id === currentId)) currentId = '';
      if (!rows.length) search.value = '';
      loadError = '';
      draw();
    } catch (error) {
      closeDrawer();
      onError(cmd === 'history_open' ? '파일을 열지 못했어요.' : cmd === 'history_reveal' ? '폴더를 열 수 없어요.' : '기록을 지우지 못했어요.', error);
    } finally {
      if (request === rev) list.removeAttribute('aria-busy');
      changing = false;
      setBusy(busy);
    }
  }
  toggle.addEventListener('click', () => {
    if (toggle.hidden) return;
    const next = sidebar.hidden;
    if (!compact.matches) {
      expanded = next;
      try { localStorage.setItem('sidebar', next ? 'shown' : 'hidden'); } catch {}
    }
    setOpen(next);
  });
  shade.addEventListener('click', closeDrawer);
  byId('newFile').addEventListener('click', () => { closeDrawer(); onNew(); });
  search.addEventListener('input', draw);
  list.addEventListener('scroll', () => hideMenu());
  for(const button of [clear,clearRecent]){
    button.addEventListener('click',()=>{hideMenu();presentDialog(confirm);});
  }
  byId('keepHistory').addEventListener('click', () => dismissDialog(confirm));
  byId('confirmClear').addEventListener('click', () => dismissDialog(confirm, () => act('history_clear')));
  byId('historyRemove').addEventListener('click', () => act('history_remove', menuItem));
  byId('historyCompare').addEventListener('click', () => {
    const item = menuItem;
    hideMenu(); closeDrawer();
    if (item && !busy && !changing) onCompare(item);
  });
  byId('historyOpen').addEventListener('click', () => act('history_open', menuItem));
  byId('historyReveal').addEventListener('click', () => act('history_reveal', menuItem));
  for (const event of ['pointerdown','focusin']) document.addEventListener(event, e => {
    if (!menu.hidden && !menu.contains(e.target) && !menuButton?.contains(e.target)) hideMenu();
  });
  window.addEventListener('blur', () => hideMenu());
  window.addEventListener('resize', () => hideMenu());
  compact.addEventListener('change', () => {
    if (!toggle.hidden) setOpen(!compact.matches && expanded, true);
  });
  document.addEventListener('keydown', e => {
    if (byId('workspace').hidden || document.querySelector('dialog[open]')) return;
    if (e.key === 'Escape') {
      if (!menu.hidden) { e.preventDefault(); hideMenu(true); }
      else if (e.target === search && search.value) { e.preventDefault(); search.value = ''; draw(); }
      else if (!shade.hidden) { e.preventDefault(); closeDrawer(); }
    }
    if ((mac ? e.metaKey : e.ctrlKey) && !e.shiftKey && !e.altKey && e.code === 'KeyF') {
      e.preventDefault();
      if (toggle.hidden) return;
      if (sidebar.hidden) toggle.click();
      search.focus(); search.select();
    }
  });
  setOpen(!compact.matches && expanded);
  return {setBusy, refresh, select, renameCurrent, closeDrawer, setEditorVisible, current: () => rows.find(row => row.id === currentId)};
}
