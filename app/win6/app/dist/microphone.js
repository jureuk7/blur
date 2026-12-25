'use strict';

// An invocation can be cancelled while native device enumeration is pending.
// Order start/cancel operations so a delayed start cannot take over the next test.
function createCaptureChannel(invoke){
  let queue=Promise.resolve();
  function enqueue(action){
    const request=queue.then(action);
    queue=request.catch(()=>{});
    return request;
  }
  return {
    start(session,kind,deviceId){
      return enqueue(async()=>{
        if(!session.cancelled)session.id=await invoke('record_start',{kind,deviceId});
      });
    },
    cancel(session){
      if(!session||session.cancelled)return;
      session.cancelled=true;
      enqueue(()=>session.id!=null?invoke('record_cancel',{id:session.id}):undefined);
    },
    clear(){enqueue(()=>invoke('clear'));}
  };
}

function createMicrophonePicker({invoke,channel,refresh,changed}){
  const $=id=>document.getElementById(id);
  const settings=$('inputSettings'),inline=$('sampleDevice');
  const select=$('inputDevice'),test=$('inputTest'),reload=$('inputReload');
  const meter=$('inputMeter'),message=$('inputMessage');
  const missing='마이크 연결이 끊겼어요. 다시 연결하거나 다른 마이크를 골라 주세요.';
  const empty='연결된 마이크가 없어요. 마이크를 연결한 뒤 목록을 새로고침해 주세요.';
  const denied='시스템 설정 → 개인정보 보호 및 보안 → 마이크에서 blur의 마이크 접근을 허용해 주세요.';
  const silent='소리가 들리지 않아요. 음소거를 풀거나 다른 마이크를 골라 주세요.';
  const detected='소리가 들어와요.';
  const idle='';
  let current=null,session=null,ticket=0,access='',loading=false,inputs=[],visible=false;
  function notice(text,error=false){
    if(message.textContent!==text)message.textContent=text;
    message.toggleAttribute('data-error',error);
    message.toggleAttribute('data-detected',text===detected);
  }
  function level(value){
    const amount=Math.min(1,Math.max(0,(Number(value)||0)*1.55));
    meter.setAttribute('aria-valuenow',String(Math.round(100*amount)));
    meter.style.setProperty('--level',amount);
  }
  function ready(){return !loading&&!!current&&access!=='denied';}
  function renderDevices(){
    select.replaceChildren(...inputs.map(d=>new Option(d.name+(d.isDefault?' (기본)':''),d.id)));
    if(!current){
      const prompt=new Option(inputs.length?'마이크 선택':'연결된 마이크 없음','');
      prompt.disabled=true;
      select.add(prompt,0);
    }
    select.value=current?.id||'';
    inline.replaceChildren(...Array.from(select.options,option=>option.cloneNode(true)));
    inline.value=select.value;
  }
  function render(){
    select.disabled=loading||inputs.length===0;
    select.title=select.selectedOptions[0]?.text||'';
    inline.title=select.title;
    reload.disabled=loading;
    reload.setAttribute('aria-busy',String(loading));
    meter.hidden=!session;
    test.disabled=!ready();
    settings.hidden=!(access==='denied'||message.textContent.includes('Windows 설정'));
    settings.textContent=access==='denied'?'시스템 설정 열기':'Windows 설정 열기';
    test.hidden=access==='denied';
    test.textContent=session?'테스트 중지':'마이크 테스트';
    test.setAttribute('aria-pressed',String(!!session));
    refresh();
  }
  function stop(announce=true){
    if(!session)return;
    const last=session;
    session=null;
    channel.cancel(last);
    level(0);
    if(announce)notice(last.signal?detected:idle);
    render();
  }
  async function load(){
    const token=++ticket;
    visible=true;
    stop(false);
    loading=true;
    notice('마이크를 찾고 있어요…');
    render();
    try{
      const result=await invoke('inputs');
      if(token!==ticket)return;
      const previous=current;
      access=result.access;
      inputs=result.devices;
      current=previous?inputs.find(d=>d.id===previous.id):inputs.find(d=>d.isDefault)||inputs[0];
      renderDevices();
      if(!inputs.length)notice(empty,true);
      else if(access==='denied')notice(denied,true);
      else if(!current)notice(missing,true);
      else notice(idle);
    }catch(e){
      if(token!==ticket)return;
      current=null;inputs=[];
      select.replaceChildren(new Option('마이크 목록을 불러오지 못했어요',''));
      inline.replaceChildren();
      notice(String(e?.message||e||empty),true);
    }finally{
      if(token===ticket){loading=false;render();}
    }
  }
  function hide(){
    visible=false;ticket++;loading=false;stop();
  }
  function reset(){
    hide();current=null;inputs=[];access='';select.replaceChildren();inline.replaceChildren();select.title='';
    notice('');level(0);
  }
  async function run(){
    if(session){stop();return;}
    if(!ready()||!visible)return;
    const job={signal:false};
    session=job;
    render();level(0);
    notice('마이크를 준비하고 있어요…');
    try{
      await channel.start(job,'monitor',current.id);
      while(session===job){
        const data=await invoke('record_poll',{id:job.id});
        if(session!==job)return;
        job.signal=job.signal||data.signal;
        level(data.level);
        if(data.done){
          session=null;
          level(0);
          notice(job.signal?detected:silent,!job.signal);
          render();return;
        }
        if(data.seconds>0){
          if(job.signal)notice(detected);
          else if(data.seconds>3)notice(silent,true);
          else notice('평소처럼 말해 보세요.');
        }
        await new Promise(resolve=>setTimeout(resolve,75));
      }
    }catch(error){
      if(session!==job)return;
      stop(false);
      const text=String(error?.message||error||silent);
      notice(text,true);
      if(text===denied)access='denied';
      if(text===missing){
        const lost=current?.id;
        inputs=inputs.filter(d=>d.id!==lost);
        current=null;
        renderDevices();
      }
      render();
    }
  }
  settings.onclick=async()=>{
    try{await invoke('input_settings');}
    catch(e){notice(String(e?.message||e||denied),true);}
  };
  test.onclick=run;
  reload.onclick=load;
  function choose(event){
    const id=event.currentTarget.value;
    stop(false);
    current=inputs.find(d=>d.id===id);
    select.value=inline.value=current?.id||'';
    notice(access==='denied'?denied:idle,access==='denied');
    changed();
    render();
  }
  select.onchange=inline.onchange=choose;
  window.addEventListener('focus',()=>{
    if(visible&&!session&&!loading&&access==='denied')load();
  });
  return {load,hide,reset,stop,ready,
    select(id){
      if(loading||access==='denied'||!inputs.some(device=>device.id===id))return false;
      if(current?.id!==id){
        select.value=id;
        choose({currentTarget:select});
      }
      return ready();
    },
    get device(){return current;}
  };
}
