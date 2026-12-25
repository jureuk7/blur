'use strict';

// The editor supplies the native file picker. Installing the optional filter
// always requires a separate, explicit confirmation, including on first run.
function createSetup({tauri, mac, personal, openFile, startEditor, setEditorVisible}) {
  const el=id=>document.getElementById(id);
  const welcome=el('welcome'), home=el('welcomeHome'), details=el('welcomeDetails');
  const pick=el('welcomeOpen'), obs=el('welcomeObs'), skip=el('welcomeSkip');
  const model=el('welcomeModel');
  const content=el('setupContent'), slot=content.parentElement, panel=el('setupPanel');
  const editor=el('editorPanel'), settings=el('settings'), back=el('settingsBack');
  const later=el('setupLater'), confirm=el('setupConfirm');
  const shortcut=el('obsShortcut');
  const guard=el('obsGuard'), retry=el('obsGuardRetry');
  let refreshId=0, guardTimer=0, guardId=0, resumeReview=false;
  let fromWelcome=false, viaShortcut=false;
  const install=el('obsChoice'), storageKey='setup.seen';
  const mic=el('welcomeMic'), micHint=el('welcomeMicHint');
  let access='unknown', checking=false, micRequest=0;
  function check(item,done,action){
    item.querySelector(".taskAction").textContent=action;
    item.classList.toggle('done',done);
  }
  async function updateMic(request=false){
    if(checking||welcome.hidden||!details.hidden)return;
    const id=++micRequest;
    checking=request;
    mic.disabled=true;
    try{
      if(request && (access==='denied'||access==='granted'||!mac))
        await tauri.core.invoke('personal_input_settings');
      const result=await tauri.core.invoke('microphone_access',{request:request&&mac&&access==='unknown'});
      if(id!==micRequest)return;
      access=result;
      check(mic,access==='granted',mac&&access==='unknown'?'허용':'설정 열기');
      micHint.textContent=!mac?'Windows 설정에서 마이크 접근을 확인하세요.':
        access==='granted'?'마이크 접근이 허용됐어요.':
        access==='denied'?'시스템 설정에서 마이크 접근을 허용하세요.':'개인 모델을 만들 때만 마이크를 써요.';
    }catch{
      if(id!==micRequest)return;
      if(request && access==='unknown' && mac){
        checking=false;
        return updateMic();
      }
      check(mic,false,'다시 확인');
      micHint.textContent='마이크 권한을 확인하지 못했어요. 다시 시도해 주세요.';
    }finally{
      if(id===micRequest){checking=false;mic.disabled=false;}
    }
  }
  mic.onclick=()=>updateMic(true);
  personal.ready.then(render);
  const live=createLiveStatus(tauri);
  const fileHint=el('welcomeFileHint').textContent;
  const obsHint=el('welcomeObsHint').textContent;
  const missingTools=mac?'파일을 열려면 FFmpeg가 필요해요. Homebrew를 쓴다면 터미널에서 brew install ffmpeg를 실행하세요.':
    '파일 편집 도구가 없어요. Windows 설치 파일을 다시 실행해 주세요.';
  let reviewing=false, sequence=0, ready=false, busy=false, state=null, finished=false;
  // The first native frame is shown only after we know which page to display.
  function present(welcome){
    if(!tauri.window?.getCurrentWindow)return;
    return tauri.core.invoke('present_window',{welcome}).catch(error=>{
      console.warn('창 크기를 바꾸지 못했어요.',error);
    });
  }
  function message(text=''){
    el('setupError').textContent=text;
    el('setupError').hidden=!text;
  }
  function installing(){
    return ready && ['available','upgrade'].includes(state?.plugin) && (welcome.hidden ? reviewing : !details.hidden);
  }
  function render(){
    const first=!welcome.hidden, status=state?.plugin;
    const upgrade=status==='upgrade';
    const available=ready && (status==='available'||upgrade);
    const selected=installing();
    const installed=status==='installed';
    const version=state?.pluginVersion;
    const label=version ? 'OBS 플러그인 · '+version+' 설치됨' : 'OBS 플러그인';
    const missing=state?.ffmpeg===false;
    check(obs,installed,installed?'필터 추가 방법':upgrade?'업데이트':status==='available'?'설치':'상태 확인');
    check(model,personal.hasModel(),personal.hasModel()?'다시 만들기':'만들기');
    el('welcomeModelHint').textContent=personal.hasModel()?'저장된 개인 모델이 있어요.':'내 목소리와 키보드 소리에 맞춰요.';
    el('welcomeFileHint').hidden=!missing;
    pick.disabled=busy || !ready || missing;
    obs.disabled=model.disabled=busy || !ready;
    pick.querySelector('kbd').hidden=missing;
    el('welcomeFileHint').textContent=missing
      ? (mac?'FFmpeg가 필요해요. Homebrew를 쓴다면 터미널에서 brew install ffmpeg를 실행하세요.':'파일 편집 도구가 없어요. Windows 설치 파일을 다시 실행해 주세요.')
      : fileHint;
    el('welcomeObsHint').textContent=ready&&!status?'설치 상태를 확인하지 못했어요.':({
      upgrade:'새 버전이 있어요.',
      installed:'플러그인이 설치됐어요.',
      conflict:'이미 설치된 플러그인을 확인해 주세요.',
      unsupported:'이 기기에서는 필터를 설치할 수 없어요.'
    })[status]||obsHint;

    el('setupTitle').textContent=installed?label:upgrade?'OBS 플러그인 업데이트':available?'OBS 플러그인 설치':'OBS 플러그인';
    install.textContent=upgrade?'업데이트':'설치하기';
    el("obsHow").hidden=first || !installed;
    install.hidden=first || !available || selected;
    el('obsHint').textContent=({
      upgrade:selected
        ? (first && version ? version+' 설치됨 · 0.6.23로 업데이트할 수 있어요.\n' : '')+'기존 플러그인을 백업한 뒤 새 버전을 설치해요.'
        :'0.6.23로 업데이트할 수 있어요.',
      installed:state?.obsRunning===false?'OBS를 열고 마이크에 blur 필터가 있는지 확인해 주세요.':'OBS 마이크에 blur 필터가 하나만 있는지 확인해 주세요.',
      conflict:'같은 이름의 플러그인이 있어요. 해당 파일을 다른 폴더로 옮긴 뒤 설정을 다시 열어 주세요.',
      unsupported:'이 컴퓨터에는 플러그인을 설치할 수 없어요.',
      available:selected?'플러그인을 설치한 뒤 OBS에서 마이크에 blur 필터를 추가해 주세요.':'방송 중에 마이크에 들어오는 타건음을 가려줘요.'
    })[status] || (ready?'설치 상태를 확인할 수 없어요.':'설치 상태 확인 중…');
    el('obsFormat').hidden=!selected;
    live.setInstalled(installed && state?.obsRunning!==false);
    el('obsLocation').hidden=!selected;
    el('obsLocation').textContent=mac?'플러그인은 이 Mac의 현재 계정에만 설치돼요.':'모든 계정에 설치돼요. 관리자 권한이 필요할 수 있어요.';
    el('needTools').hidden=!missing;
    el('needTools').textContent=missingTools;
    el('obsLabel').textContent=label;
    el('obsActions').hidden=!first && !selected;
    later.textContent=first?'이전':'취소';
    later.hidden=finished || (!first && !selected);
    confirm.textContent=busy?(upgrade?'업데이트 중…':'설치 중…'):selected?(upgrade?'업데이트':'플러그인 설치'):finished?'완료':'확인';
    install.disabled=busy||!available;
    later.disabled=back.disabled=busy;
    confirm.disabled=busy || !ready;
    content.setAttribute('aria-busy',String(busy||!ready));
  }
  function page(showDetails, focusTarget){

    pick.classList.remove('over');
    home.hidden=showDetails;
    details.hidden=!showDetails;
    if(!showDetails)updateMic();
    const title=showDetails?'setupTitle':'welcomeTitle';
    el('welcomeMain').setAttribute('aria-labelledby',title);
    render();
    if(focusTarget)focusAfterNavigation(focusTarget);
    else el(title).focus({preventScroll:true});
  }
  // Both views stay mounted so returning preserves the recording and its tracks.
  function setSettingsOpen(open,focus=true){
    if(busy || (open && settings.disabled) || (!open && personal.back()))return false;
    editor.hidden=open;
    panel.hidden=back.hidden=!open;
    settings.setAttribute('aria-pressed',String(open));
    setEditorVisible(!open);
    if(focus){
      const target=open ? back : el('sidebar').hidden ? el('pick') : viaShortcut ? shortcut : settings;
      focusAfterNavigation(target);
    }
    return true;
  }
  async function show(first){
    if(document.querySelector('dialog[open]')||busy)return;
    if(!first){
      if(!setSettingsOpen(true)||reviewing)return;
      panel.scrollTop=0;
    }
    const current=++sequence;
    reviewing=finished=ready=false;
    state=null;message();
    if(first){
      details.append(content);
      welcome.hidden=false;
      page(false);
      await present(true);
      if(current!==sequence)return;
    }else render();
    try{
      const value=await tauri.core.invoke('setup_status');
      if(current!==sequence)return;
      state=value;
    }catch(e){
      if(current!==sequence)return;
      message(String(e?.message||e));
    }
    ready=true;render();
  }
  function remember(){
    try{localStorage.setItem(storageKey,'1');}catch{}
  }
  function leave(focusEditor=true){
    if(busy || welcome.hidden)return;

    ++sequence;
    pick.classList.remove('over');
    welcome.hidden=true;
    slot.append(content);
    if(!fromWelcome)remember();
    const shown=present(false);
    startEditor();
    if(focusEditor)focusAfterNavigation(el('pick'));
    return shown;
  }
  settings.onclick=()=>{viaShortcut=false;show(false);};
  shortcut.onclick=async()=>{
    viaShortcut=true;
    await show(false);
    if(panel.hidden || !viaShortcut)return;
    el('obsLabel').focus({preventScroll:true});
    el('setupContent').scrollIntoView({block:'nearest'});
  };
  back.onclick=()=>setSettingsOpen(false);
  skip.onclick=()=>leave();
  model.onclick=()=>{
    if(busy||welcome.hidden)return;
    fromWelcome=true;
    leave(false);
    if(!setSettingsOpen(true,false))return;
    // Reuse the initial status. Opening the wizard only enumerates inputs.
    render();
    panel.scrollTop=0;
    personal.start({fromWelcome:true});
  };
  pick.onclick=async()=>{await leave();openFile();};
  // Only an explicit setup action should interrupt the user. OBS is never
  // closed by blur. A native recheck also protects against launch races.
  function currentView(){
    return !welcome.hidden || (!panel.hidden && el('personalSetup').hidden);
  }
  async function refreshStatus(){
    if(!ready || busy || !currentView() || document.hidden || guard.open)return;
    const id=++refreshId, previous=sequence;
    try{
      const value=await tauri.core.invoke('setup_status');
      if(id!==refreshId || previous!==sequence || busy || !currentView() || guard.open)return;
      if(value.plugin!==state?.plugin || value.pluginVersion!==state?.pluginVersion){
        reviewing=finished=false;
        message();
      }
      state=value;
      render();
    }catch{
      // Keep any open work intact. Installation always checks again.
    }
  }
  function explain(running){
    const title=running?'OBS를 종료해 주세요':'OBS 실행 여부를 확인할 수 없어요';
    if(el('obsGuardTitle').textContent===title)return;
    el('obsGuardTitle').textContent=title;
    el('obsGuardHint').textContent=running
      ?'방송이나 녹화를 마친 뒤 OBS를 완전히 종료해 주세요.\n종료되면 이전 화면으로 돌아가요.'
      :'OBS를 완전히 종료한 뒤 다시 확인해 주세요.';
  }
  async function runningNow(){
    try{return await tauri.core.invoke('obs_running');}catch{return null;}
  }
  function watch(){
    clearTimeout(guardTimer);
    if(guard.open && !guard.inert && !document.hidden)
      guardTimer=setTimeout(()=>recheck(false),1000);
  }
  async function recheck(manual){
    if(!guard.open||guard.inert)return;
    clearTimeout(guardTimer);
    const id=++guardId;
    if(manual){retry.disabled=true;retry.setAttribute('aria-busy','true');}
    const running=await runningNow();
    if(id!==guardId || !guard.open || guard.inert)return;
    if(manual){retry.disabled=false;retry.removeAttribute('aria-busy');}
    if(running===false){
      resumeReview=true;
      dismissDialog(guard);
    }else{
      explain(running===true);
      watch();
    }
  }
  function waitForObs(running){
    if(!installing() || !currentView() || guard.open)return;
    ++refreshId;
    resumeReview=false;
    retry.disabled=false;
    retry.removeAttribute('aria-busy');
    explain(running===true);
    presentDialog(guard);
    watch();
  }
  guard.addEventListener('close',()=>{
    ++guardId;
    clearTimeout(guardTimer);
    if(!resumeReview){later.click();return;}
    // Re-read the installed bundle. Never auto-install on a timer.
    refreshStatus().then(()=>{
      if(!guard.open && currentView() && installing())focusAfterNavigation(confirm);
    });
  });
  retry.onclick=()=>recheck(true);
  el('obsGuardCancel').onclick=()=>dismissDialog(guard);
  function onReturn(){
    if(document.hidden){clearTimeout(guardTimer);return;}
    updateMic();
    if(guard.open){if(!retry.disabled)recheck(false);}
    else refreshStatus();
  }
  window.addEventListener('focus',onReturn);
  document.addEventListener('visibilitychange',onReturn);
  window.addEventListener('pagehide',()=>{++guardId;++refreshId;clearTimeout(guardTimer);});
  async function checkReview(){
    if(!installing())return;
    const id=++refreshId;
    const running=await runningNow();
    if(id===refreshId && !busy && running!==false)waitForObs(running);
  }
  const guide=createObsGuide(mac);
  el('obsHow').onclick=guide;
  obs.onclick=()=>{
    if(state?.plugin==='installed'){guide();return;}
    page(true);checkReview();
  };
  later.onclick=()=>{
    if(state)message();
    if(welcome.hidden){
      reviewing=false;render();
      focusAfterNavigation(install);
      return;
    }
    page(false,obs);
  };
  install.onclick=()=>{
    reviewing=true;message();render();
    focusAfterNavigation(later);
    el('obsActions').scrollIntoView({block:'nearest'});
    checkReview();
  };
  confirm.onclick=async()=>{
    if(busy||!ready||guard.open)return;
    if(!installing()){
      if(!welcome.hidden)page(false,obs);
      return;
    }
    ++refreshId;
    busy=true;message();render();
    let block;
    try{
      const latest=await tauri.core.invoke('setup_status');
      const changed=latest.plugin!==state.plugin || latest.pluginVersion!==state.pluginVersion;
      state=latest;
      if(changed){reviewing=false;return;}
      if(latest.obsRunning!==false){block=latest.obsRunning===true;return;}
      state=await tauri.core.invoke('install_obs',{upgrade:state.plugin==='upgrade'});
      reviewing=false;
      finished=state.plugin==='installed';
    }catch(e){
      const code=String(e?.message||e||'플러그인을 설치하지 못했어요.');
      if(code==='obs_running'||code==='obs_unknown')block=code==='obs_running';
      else message(code);
    }finally{
      busy=false;render();
      if(block!==undefined)waitForObs(block);
      if(finished){
        if(!welcome.hidden)page(false);
        (welcome.hidden?el('obsHow'):obs).focus();
        guide();
      }
    }
  };
  document.addEventListener('keydown',event=>{
    if(event.defaultPrevented||event.isComposing||event.altKey||event.shiftKey||guard.open||el("obsGuide").open)return;
    if(welcome.hidden){
      if(!panel.hidden&&event.key==='Escape'&&!document.querySelector('dialog[open]')){
        event.preventDefault();
        if(reviewing && el('personalSetup').hidden)later.click();else setSettingsOpen(false);
      }
      return;
    }
    if(event.key==='Escape'&&!details.hidden){
      event.preventDefault();
      if(!busy)(finished?confirm:later).click();
    }else if((mac?event.metaKey:event.ctrlKey)&&event.code==='KeyO'){
      event.preventDefault();
      if(!home.hidden&&!event.repeat)pick.click();
    }
  });
  let seen=false;
  try{seen=localStorage.getItem(storageKey)==='1';}catch{}
  async function start(){
    // A one-off launch preview never clears an existing first-run preference.
    const preview=seen && tauri.window?.getCurrentWindow &&
      await tauri.core.invoke('preview_welcome').catch(()=>false);
    if(seen&&!preview){startEditor();present(false);}
    else show(true);
  }
  start();
  return {
    cancelModel(){
      if(!fromWelcome)return;
      fromWelcome=false;
      setSettingsOpen(false,false);
      workspace.hidden=true;
      show(true);
    },
    commitModel(){
      if(fromWelcome)this.cancelModel();
    },
    dropTarget:()=>!welcome.hidden&&!home.hidden&&!pick.disabled ? pick : null,
    enterEditor:leave,
    revealEditor:()=>panel.hidden||setSettingsOpen(false,false)
  };
}
