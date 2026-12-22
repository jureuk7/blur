'use strict';

// Installed files do not imply an attached, enabled filter. Only report
// running filters observed through the local status page, never stream safety.
function createLiveStatus(tauri) {
  const root=document.getElementById('obsLive');
  const copy={
    active:['필터 작동 중','방송 전에 짧게 녹화해서 목소리와 키보드 소리를 확인해 보세요.'],
    idle:['마이크 입력 대기 중',''],
    disabled:['필터가 꺼져 있어요','필터를 켜야 원래 키보드 소리가 줄어들어요.'],
    muted:['마이크 음소거 중',''],
    format:['마이크 소리가 나지 않아요','OBS 설정 → 오디오에서 샘플 레이트를 48 kHz로 바꾼 뒤 OBS를 다시 시작해 주세요.'],
    fault:['필터 오류로 마이크 소리가 나지 않아요','방송을 마친 뒤 OBS를 다시 시작해 주세요.'],
    waiting:['필터 상태 확인 중…',''],
    unknown:['필터 작동 여부를 확인할 수 없어요','']
  };
  let running=false, visible=false, installed=false, cycle=0, timer=0, stamp='';
  function node(tag, cls, label) {
    const element=document.createElement(tag);
    element.className=cls;
    if(label)element.textContent=label;
    return element;
  }
  // Volume changes must never recreate an announcement or move keyboard focus.
  function show(rows) {
    if(!rows?.length)rows=[{state:'unknown'}];
    const editor=document.getElementById('personalEnable');
    const model=editor && !editor.disabled && document.getElementById('welcome').hidden ? editor.checked : null;
    const key=JSON.stringify([model,rows.map(({state,rate,personal,texture})=>[state,rate,personal,texture])]);
    if(stamp!==key){
      const cards=rows.map(({state,rate,personal,texture},i)=>{
        const row=node('div','liveRow');
        const [caption,help]=copy[state]||copy.unknown;
        row.dataset.state=state;
        const heading=node('div','liveHeading');
        const label=node('strong','liveLabel',rows.length>1?'필터 '+(i+1)+' · '+caption:caption);
        label.setAttribute('role','status');
        heading.append(label);
        if(state==='active'){
          const meter=node('div','liveMeter');
          meter.setAttribute('role','meter');
          meter.setAttribute('aria-label','입력 음량');
          meter.setAttribute('aria-valuemin','0');
          meter.setAttribute('aria-valuemax','100');
          meter.append(node('span','liveFill'));
          heading.append(meter);
        }
        row.append(heading);
        if(rate>0){
          const differs=model!==null && model!==personal && state==='active';
          const liveModel=personal?'개인 모델':'기본 모델';
          const detail=[(rate/1000)+' kHz',texture?'바꾸기':'줄이기',differs?'OBS '+liveModel:liveModel];
          if(differs)detail.push('편집기 '+(model?'개인 모델':'기본 모델'));
          row.append(node('span','liveDetail',detail.join(' · ')));
          if(differs){
            // Settings already explains the required OBS restart while
            // a profile exists. Keep that hint here only after deletion.
            if(document.getElementById('personalManage').hidden)
              row.append(node('span','liveHint',document.querySelector('#personalManage p').textContent));
            return row;
          }
        }
        if(help && (state!=='active'||i===0))row.append(node('span','liveHint',help));
        return row;
      });
      root.replaceChildren(...cards);
      if(document.activeElement?.id==='obsLabel' && running && rows[0].state!=='waiting')
        root.scrollIntoView({block:'nearest'});
      stamp=key;
    }
    rows.forEach((r,i)=>{
      const meter=root.children[i].querySelector('.liveMeter');
      if(!meter)return;
      const level=Math.min(1,Math.max(0,Number(r.level)||0));
      meter.setAttribute('aria-valuenow',String(Math.round(level*100)));
      meter.firstElementChild.style.transform='scaleX('+level+')';
    });
  }
  async function poll(token){
    let deadline;
    try{
      const response=await Promise.race([
        tauri.core.invoke('live_status'),
        new Promise(resolve=>{deadline=setTimeout(()=>resolve(null),1100);})
      ]);
      if(token===cycle)show(response?.filters);
    }catch{
      if(token===cycle)show([]);
    }finally{
      clearTimeout(deadline);
    }
    if(token===cycle)timer=setTimeout(()=>poll(token),320);
  }
  function refresh(){
    const next=installed && visible && !document.hidden;
    if(next===running)return;
    running=next;
    clearTimeout(timer);
    ++cycle;
    show([{state:'waiting'}]);
    if(running)poll(cycle);
  }
  // The node moves between the welcome view and Settings. No background
  // calls while the editor or wizard is shown or the document is hidden.
  const observer=new IntersectionObserver(([entry])=>{
    visible=entry.isIntersecting;
    refresh();
  });
  observer.observe(root);
  document.addEventListener('visibilitychange',refresh);
  window.addEventListener('pagehide',()=>{visible=false;refresh();observer.disconnect();});
  return {setInstalled(value){
    installed=value;
    root.hidden=!installed;
    if(installed&&!root.childElementCount)show([{state:'waiting'}]);
    refresh();
  }};
}
