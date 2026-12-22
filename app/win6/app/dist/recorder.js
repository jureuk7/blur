'use strict';

// Completion requests a device stop. Only a released, accepted take can
// replace an earlier one. Cancellation never commits partial audio.
function createSampleRecorder({invoke,channel,accept,refresh,lock,showError}){
  const minimum=6;
  let live=null;
  function reset(session){
    live=null;
    session.row.live.hidden=true;
    session.row.guide?.reset();
    session.row.live.querySelector('path').removeAttribute('d');
    refresh();
  }
  function cancel(){
    if(!live||live.accepting)return;
    const session=live;
    reset(session);
    channel.cancel(session);
  }
  function fail(session,error){
    if(session!==live)return;
    reset(session);
    channel.cancel(session);
    showError(session.row,String(error?.message||error||'마이크를 사용할 수 없어요.'));
    focusAfterNavigation(session.row.record);
  }
  async function finish(){
    const session=live;
    if(!session||session.stopping||session.seconds<minimum)return;
    session.stopping=true;
    session.row.finish.disabled=true;
    session.row.state.textContent='녹음 마무리 중…';
    try{await invoke('record_stop',{id:session.id});}
    catch(error){fail(session,error);}
  }
  function draw(session,{level,seconds,countdown=0,ready=true}){
    const {row,peaks}=session;
    const t=session.seconds=Math.max(0,seconds);
    const active=t>0,counting=ready&&countdown>0;
    row.live.classList.toggle('counting',counting);
    const beats=row.live.querySelector('.countBeats');
    beats.hidden=!counting;
    if(counting)beats.querySelector('strong').textContent=String(countdown);
    row.guide?.update(t,counting);
    const status=counting?countdown+'초 뒤 녹음을 시작해요':active?'녹음 중':'마이크 준비 중…';
    if(!session.stopping&&row.state.textContent!==status)row.state.textContent=status;
    row.live.classList.toggle('listening',active);
    row.clock.hidden=row.finish.hidden=!active;
    row.finish.disabled=session.stopping||t<minimum;
    const text=t<minimum?Math.ceil(minimum-t)+'초 후 완료 가능':'녹음 완료';
    if(row.finish.textContent!==text)row.finish.textContent=text;
    row.clock.textContent=Math.floor(t/60)+':'+String(Math.floor(t%60)).padStart(2,'0');
    if(!active)return;
    // Last few seconds of actual meter readings. The graph scrolls as
    // recording continues, independently of the eight-second reading guide.
    peaks.copyWithin(0,1);
    peaks[peaks.length-1]=Math.max(0,Math.min(1,level||0));
    let path='';
    for(let i=0;i<peaks.length;i++){
      const h=1+29*Math.sqrt(peaks[i]);
      path+='M'+(i*10+5)+' '+(33-h).toFixed(1)+'v'+(2*h).toFixed(1);
    }
    row.live.querySelector('path').setAttribute('d',path);
  }
  async function start(row,deviceId){
    if(live)return;
    const session={row,seconds:0,peaks:new Float32Array(50)};
    live=session;
    refresh();
    row.live.hidden=false;
    draw(session,{seconds:0,level:0});
    row.live.focus({preventScroll:true});
    try{
      await channel.start(session,row.kind,deviceId);
      if(session!==live)return;
      while(session===live){
        const data=await invoke('record_poll',{id:session.id});
        if(session!==live)return;
        draw(session,data);
        if(data.done){
          session.accepting=true;
          lock(true);
          try{
            const clip=await invoke('record_accept',{id:session.id});
            if(session!==live)return;
            reset(session);
            accept(row,clip);
          }finally{lock(false);}
          return;
        }
        await new Promise(resolve=>setTimeout(resolve,80));
      }
    }catch(error){fail(session,error);}
  }
  return {start,finish,cancel,get row(){return live?.row;}};
}
