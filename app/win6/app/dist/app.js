'use strict';

(() => {
  const {savedActions, openSaved, revealSaved, pick, options, filename, fileinfo, pickLabel, mic, texture, suppress, soundHint,
    videoFormat, audioFormat, format, save, cancel, normal, feedback, message, detail, bar,
    guide, help, closeHelp, appearanceModes, editorPanel, settings:settingsButton,
    micInfo, signal, compareOpen, videoOpen, editorFooter, editorActions} = Object.fromEntries(
      Array.from(document.querySelectorAll('[id]'), node => [node.id, node])
    );
  const tauri = window.__TAURI__;
  const workspace = document.getElementById('workspace');
  const fileHeadline = document.getElementById('fileHeadline');
  const fileArea = pick.parentElement, meta = filename.parentElement;

  const empty = [filename.textContent, fileinfo.textContent, pickLabel.textContent];
  let source = null;
  let task = 'idle';
  let progress = 0;

  const windows = /^Win/i.test(navigator.platform);
  document.documentElement.classList.toggle('windows',windows);
  const mac = /Mac/i.test(navigator.platform);
  document.documentElement.classList.toggle('mac',mac);
  for(const key of document.querySelectorAll('[data-shortcut]')){
    key.textContent=(mac?'⌘':'Ctrl ')+key.dataset.shortcut;
  }
  const historyPanel = createHistory({
    tauri, mac, visibleName, onError:fail,
    onOpen: item => readFile(undefined, item),
    onCompare: async item => { if (await readFile(undefined, item)) openComparison(); },
    onNew: () => readFile(undefined, null, true)
  });
  const project = createProjectTitle({visibleName, history:historyPanel, fail});
  const comparison = createComparison(tauri);
  const preview = createTrackPreview(tauri, fail);
  const formats = {video:['mkv','mp4','mov'], audio:['m4a','mp3','wav','flac']};
  const chosenFormat = {};
  function preferredFormat(group){
    try{
      const value=localStorage.getItem('export.'+group);
      if(formats[group].includes(value))return value;
    }catch{}
    return formats[group][0];
  }
  const micList=createMicList({tauri,preview,trackOption});
  let video;
  const tracks = createTrackReview({tauri, preview, trackOption, onApply:()=>{show();controls();}, save:renderFile});
  function setFormat(group, value=chosenFormat[group]) {
    const types = formats[group];
    (group==='video' ? videoFormat : audioFormat).checked = true;
    format.replaceChildren(...types.map(type=>new Option(type.toUpperCase(),type)));
    format.value = types.includes(value) ? value : types[0];
    chosenFormat[group] = format.value;
  }
  function settings() {
    return {mic:Number(mic.value), extras:tracks.selected(),
      texture:texture.checked, format:format.value};
  }
  function openVideo() {
    if (!source?.video || videoOpen.disabled || document.querySelector('dialog[open]')) return;
    preview.pause();
    if (tracks.needsReview()) {tracks.open(false,openVideo);return;}
    video ||= createVideoPreview(tauri);
    video.open({...settings(), selection:preview.selection(), duration:source.duration, name:project.text()});
  }
  videoOpen.addEventListener('click',openVideo);
  function openComparison() {
    if (!source || compareOpen.disabled || document.querySelector('dialog[open]')) return;
    preview.pause();
    const chosen = settings();
    const record = historyPanel.current();
    const matches = record && ['mic','texture','format'].every(k => chosen[k] === record[k]) &&
      chosen.extras.join(',') === record.extras.join(',');
    comparison.open({ ...chosen, selection:preview.selection(), onReturn:preview.restore, name:project.text(), duration:source.duration,
      historyId:matches ? record.id : null, output:matches ? visibleName(record.output) : '' });
  }
  compareOpen.addEventListener('click', openComparison);
  let historyWarning = '';
  const systemTheme=matchMedia('(prefers-color-scheme: dark)');
  const modes=Array.from(appearanceModes.querySelectorAll('input'));
  let mode='system';
  try{mode=localStorage.getItem('appearance')||mode;}catch{}
  if(!modes.some(input=>input.value===mode))mode='system';
  const contrast=matchMedia('(forced-colors: active)');
  function syncCaption(){
    const color=getComputedStyle(document.documentElement).getPropertyValue('--side').trim();
    const rgb=!contrast.matches && /^#[0-9a-f]{6}$/i.test(color)?parseInt(color.slice(1),16):null;
    tauri.core.invoke('set_caption_color',{rgb}).catch(console.warn);
  }
  if(windows)contrast.addEventListener('change',syncCaption);
  function applyAppearance(){
    const dark=mode==='dark'||(mode==='system'&&systemTheme.matches);
    document.documentElement.dataset.color=dark?'dark':'light';
    const win=tauri?.window?.getCurrentWindow?.();
    if(win?.setTheme)win.setTheme(mode==='system'?null:mode).catch(()=>{}).then(()=>{
      if(windows)syncCaption();
    });
  }
  for (const input of modes){
    input.checked=input.value===mode;
    input.addEventListener('change',()=>{
      if(!input.checked)return;
      mode=input.value;
      try{localStorage.setItem('appearance',mode);}catch{}
      applyAppearance();
    });
  }
  applyAppearance();
  systemTheme.addEventListener('change',()=>{if(mode==='system')applyAppearance()});
  document.addEventListener('keydown',e=>{
    if(document.querySelector('dialog[open]'))return;
    if(e.isComposing || e.keyCode===229)return;
    if(!workspace.hidden && !editorPanel.hidden && (mac?e.metaKey:e.ctrlKey)&&!e.altKey&&!e.shiftKey){
      const btn={KeyO:pick,KeyS:save}[e.code];
      if(btn){e.preventDefault();if(!btn.disabled){historyPanel.closeDrawer();btn.click();}}
    }
  });

  function updateWave(keepRange=false){
    const hasMic=!!source && mic.value!=='';
    signal.hidden=!hasMic;
    preview.setTrack(hasMic?Number(mic.value):null,source?.duration||0,keepRange);
    micInfo.textContent=source?.tracks.length===1
      ? '목소리와 키보드 소리가 들리는지 확인해 주세요.'
      : '목소리와 키보드 소리가 함께 녹음된 트랙을 골라 주세요.';
  }
  // Metadata can be supplied by arbitrary files. Keep it entirely within text nodes.
  function visibleName(text) {
    return String(text || '').replace(/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/gu, ' ').trim();
  }
  function duration(seconds) {
    if (!Number.isFinite(seconds) || seconds <= 0) return '길이 정보 없음';
    const whole = Math.floor(seconds);
    const fields = [Math.floor(whole/3600), Math.floor(whole/60)%60, whole%60];
    return fields.slice(whole >= 3600 ? 0 : 1).map(n => String(n).padStart(2, '0')).join(':');
  }
  function trackOption(track) {
    const number = '트랙 ' + (track.index+1);
    const title = visibleName(track.title).slice(0, 80).split(' · ').filter(part=>part!==number).join(' · ');
    const codec = visibleName(track.codec).toUpperCase().slice(0, 14);
    const channels = track.channels > 0 ? track.channels + 'ch' : '';
    const label = [number, title && !/^track *[0-9]+$/i.test(title) ? title : [codec,channels].filter(Boolean).join(' ')]
      .filter(Boolean).join(' · ');
    return new Option(label, String(track.index));
  }
  function controls() {
    const busy = task !== 'idle';
    preview.setBusy(busy);
    historyPanel.setBusy(busy);
    document.getElementById('obsShortcut').disabled=settingsButton.disabled=busy;
    project.setBusy(busy);
    pick.disabled = busy;
    options.disabled = busy;
    mic.disabled = !source;
    tracks.refresh(busy);
    micList.refresh(source,busy);
    preview.setMix({texture:texture.checked,extras:tracks.needsReview()?[]:tracks.selected(),trackCount:source?.tracks.length||0});
    videoFormat.disabled = !source?.video;
    soundHint.firstElementChild.setAttribute('aria-hidden',String(!texture.checked));
    soundHint.lastElementChild.setAttribute('aria-hidden',String(texture.checked));
    save.disabled = busy || !source || mic.value === '';
    save.hidden = task === 'rendering' || task === 'stopping';
    compareOpen.disabled = save.disabled;
    compareOpen.hidden = save.hidden;
    videoOpen.disabled = save.disabled || !source?.video;
    videoOpen.hidden = save.hidden || !source?.video || mic.value==='';
    cancel.hidden = !save.hidden;
    cancel.disabled = task !== 'rendering';
    cancel.textContent = task === 'stopping' ? '취소 중…' : '저장 취소';
    bar.hidden = !save.hidden;
    normal.textContent = !source || mic.value === '' ? ''
      : source.tracks.length===1 && source.tracks[0].channels>1 ? '한 트랙에 함께 녹음한 게임 소리도 모노로 저장돼요.'
      : source.tracks.length===1 && source.video ? '같이 녹음한 게임 소리도 달라질 수 있어요.'
      : tracks.needsReview() ? '함께 저장할 게임 소리나 음악을 확인해 주세요.'
      : source.tracks.length>1 && !tracks.selected().length ? '마이크만 저장해요. 다른 트랙의 게임 소리나 음악은 빠져요.'
      : tracks.keepSeparate() ? '선택한 배경음은 편집용 트랙에도 원래 소리 그대로 남아요.'
      : '원래 키보드 소리가 일부 남을 수 있어요.';
    if(source){
      const label='전체 구간 저장'+(source.duration>0?' · '+duration(source.duration):'');
      save.title=label;
    }
    mic.title = mic.selectedOptions[0]?.text || '';
  }
  function show(kind = '', heading = '', body = '') {
    const opening = !source && task==='opening' && kind==='working';
    editorPanel.classList.toggle('opening',opening);
    editorFooter.hidden = !source && (!kind || opening);
    pick.setAttribute('aria-busy',String(task==='opening' && kind==='working'));
    if(!source)filename.textContent=opening ? heading : empty[0];
    savedActions.hidden = kind !== 'success';
    feedback.className = kind;
    message.textContent = heading;
    detail.removeAttribute('title');
    detail.textContent = body;
    detail.hidden = !body;
    feedback.hidden = !kind;
    normal.hidden = !!kind;
  }
  function fail(heading, err) {
    show('error', heading, String(err?.message || err || '다시 시도해 주세요.'));
  }
  function displayFile(info, previous, reset = false) {
    source = info;
    editorPanel.classList.toggle('empty',!info);
    options.hidden = editorActions.hidden = !info;
    pick.classList.toggle('ready', !!info);
    // Use the same picker and shortcut for both the drop target and the
    // document toolbar. Only the button opens a file once one is loaded.
    project.reset(info?.name, previous?.projectTitle);
    meta.hidden = !!info;
    fileHeadline.hidden=!info;
    if(info&&pick.parentElement!==fileHeadline){
      fileHeadline.append(pick);
    }else if(!info&&pick.parentElement!==fileArea){
      fileArea.prepend(pick);
    }
    mic.replaceChildren();
    if (info) {
      pickLabel.textContent = '파일 변경';
      if (info.tracks.length > 1) mic.add(new Option('트랙 선택', ''));
      for (const track of info.tracks) mic.add(trackOption(track));
    } else {
      [filename.textContent, fileinfo.textContent, pickLabel.textContent] = empty;
      filename.removeAttribute('title');
      mic.add(new Option('트랙 선택', ''));
    }
    chosenFormat.audio = preferredFormat('audio');
    chosenFormat.video = preferredFormat('video');
    if (previous) {
      mic.value = String(previous.mic);
      (previous.texture ? texture : suppress).checked = true;
      setFormat(info.video && formats.video.includes(previous.format) ? 'video' : 'audio',previous.format);
    } else {
      if (reset) texture.checked=true;
      setFormat(info?.video ? 'video' : 'audio');
    }
    tracks.reset(source,previous);
    historyPanel.select(previous?.id);
    updateWave();
  }
  async function readFile(path, previous = null, reset = false) {
    if (workspace.hidden || task !== 'idle' || document.querySelector('dialog[open]')) return;
    if(!setup.revealEditor())return;
    project.commit();
    task = 'opening';
    controls();
    show('working', '파일 여는 중…');
    try {
      const info = previous ? await tauri.core.invoke('history_restore', {id:previous.id})
        : path === undefined ? await tauri.core.invoke('pick')
        : await tauri.core.invoke('open_drop', {path});
      if (info) {
        if (!info.tracks?.length) throw new Error('소리가 녹음된 파일을 골라 주세요.');
        displayFile(info, previous, reset);
      }
      show();
      return !!info;
    } catch (err) {
      if (!previous) displayFile(null);
      fail('파일을 열 수 없어요.', err);
    } finally {
      task = 'idle';
      controls();
    }
  }
  function onProgress({payload}) {
    if (task !== 'rendering' || !Number.isFinite(payload)) return;
    progress = Math.max(progress, Math.min(100, Math.floor(payload * 100)));
    bar.value = progress;
    show('working', progress === 100 ? '저장 중…'
      : '저장 중 ' + progress + '%');
  }
  async function renderFile() {
    if (task !== 'idle' || save.disabled || !source) return;
    if (tracks.needsReview()) {tracks.open(true);return;}
    project.commit();
    const params = {...settings(),keepSeparate:tracks.keepSeparate(),projectTitle:project.value()};
    historyWarning = '';
    task = 'rendering';
    progress = 0;
    bar.removeAttribute('value');
    show('working', '저장할 폴더를 골라 주세요.');
    controls();
    try {
      const path = await tauri.core.invoke('render_file', params);
      if (path) {
        show('success','파일을 저장했어요.',visibleName(path.split(/[\\/]/).pop()));
        detail.title=path;
        if (historyWarning) detail.textContent = historyWarning;
        await historyPanel.refresh(visibleName(path.split(/[\\/]/).pop()));
      }
      else if (task === 'stopping') show('info', '저장을 취소했어요.');
      else show();
    } catch (err) {
      const text = String(err?.message || err);
      if (task === 'stopping' && /취소|cancell?ed/i.test(text)) show('info', '저장을 취소했어요.');
      else fail('파일을 저장할 수 없어요.', err);
    } finally {
      task = 'idle';
      controls();
    }
  }
  async function cancelRender() {
    if (task !== 'rendering') return;
    task = 'stopping';
    controls();
    show('working', '취소 중…');
    try {
      await tauri.core.invoke('cancel');
    } catch (err) {
      if (task === 'stopping') {
        task = 'rendering';
        controls();
        fail('저장을 취소하지 못했어요.', err);
      }
    }
  }
  document.getElementById('obsShortcut').addEventListener('click',preview.pause);
  settingsButton.addEventListener('click',preview.pause);
  help.addEventListener('click', () => {preview.pause();presentDialog(guide);});
  document.getElementById('historyClear').addEventListener('click',preview.pause);
  closeHelp.addEventListener('click', () => dismissDialog(guide));
  guide.addEventListener('close', () => {
    if (!guide.open && document.activeElement === document.body) focusAfterNavigation(help);
  });
  pick.addEventListener('click', () => readFile());
  options.addEventListener('change', event => {
    if (event.target === mic) {tracks.reset(source);updateWave(true);}
    if (event.target === audioFormat || event.target === videoFormat) setFormat(event.target.value);
    if (event.target === format) {
      const group=videoFormat.checked?'video':'audio';
      chosenFormat[group]=format.value;
      try{localStorage.setItem('export.'+group,format.value);}catch{}
    }
    show();
    controls();
  });
  for (const button of [openSaved, revealSaved]) {
    button.addEventListener('click', async () => {
      if (savedActions.hidden) return;
      const output = detail.title;
      button.disabled = true;
      try {
        await tauri.core.invoke('open_export', {folder: button === revealSaved});
      } catch (error) {
        if (!savedActions.hidden && detail.title === output) {
          detail.hidden = false;
          detail.textContent = String(error?.message || error);
        }
      } finally {
        button.disabled = false;
      }
    });
  }
  save.addEventListener('click', renderFile);
  cancel.addEventListener('click', cancelRender);
  window.addEventListener('dragover', e => e.preventDefault());
  window.addEventListener('drop', e => e.preventDefault());
  window.addEventListener('blur',clearDrop);
  controls();
  if (!tauri?.event?.listen || !tauri.core?.invoke) {
    workspace.hidden=false;
    pick.disabled = options.disabled = true;
    show('error', 'blur 앱에서 열어 주세요.', '웹 브라우저에서는 파일을 처리할 수 없어요.');
    return;
  }
  const personal=createPersonalModel({tauri,visibleName,onCancel:()=>setup.cancelModel(),onChange:()=>{
    setup.commitModel();
    historyPanel.select();
    preview.invalidate();
    show();
    controls();
  }});
  const setup=createSetup({tauri,mac,personal,openFile:()=>readFile(),setEditorVisible:historyPanel.setEditorVisible,
    startEditor:()=>{
      workspace.hidden=false;
      historyPanel.refresh();
    }
  });
  function clearDrop(){
    document.querySelectorAll('button.over').forEach(button=>button.classList.remove('over'));
    if(!source && task==='idle')filename.textContent=empty[0];
  }
  createUpdates(tauri, () => task === 'idle' && !source && !workspace.hidden && !editorPanel.hidden);
  const listen = tauri.event.listen;
  Promise.all([
    listen('progress', onProgress),
    listen('review-progress', tracks.progress),
    listen('history-error', ({payload}) => {
      historyWarning = String(payload);
      if (feedback.classList.contains('success')) detail.textContent = historyWarning;
    }),
    listen('tauri://drag-enter', () => {
      if (editorPanel.hidden || task !== 'idle' || document.querySelector('dialog[open]')) return;
      (workspace.hidden ? setup.dropTarget() : pick)?.classList.add('over');
      if(!workspace.hidden && !source)filename.textContent='여기에 놓으세요';
    }),
    listen('tauri://drag-leave', clearDrop),
    listen('tauri://drag-drop', ({payload}) => {
      clearDrop();
      if (editorPanel.hidden || task !== 'idle' || document.querySelector('dialog[open]')) return;
      if (workspace.hidden){
        if (!setup.dropTarget()) return;
        setup.enterEditor();
      }
      const paths = payload?.paths;
      if (paths?.length !== 1 || typeof paths[0] !== 'string' || !paths[0]) {
        show('error', '파일은 하나씩 열어 주세요.');
        return;
      }
      historyPanel.closeDrawer();
      readFile(paths[0]);
    }),
  ]).catch(err => fail('파일을 끌어 놓거나 저장 상태를 보는 기능에 문제가 생겼어요.', err));
})();
