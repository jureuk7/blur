'use strict';

// Auditioning another track never changes which tracks will be exported.
// A manual range takes precedence over each track's automatic sample point.
function createAudition(invoke,notice,root,prefix='review'){
  let active=null, fileEnd=0, anchor=null, page=0;
  const timeline=createTimeline(root,prefix,(_bounds,at)=>{
    anchor=at;
    notice('');
    timeline.mark(at);
    if(active)begin(active,at);
  },notice);
  const player=createChunkPlayer({
    async load(at,to){
      const raw=await invoke('track_preview',{mic:active.index,start:at});
      return originalPage(raw,at,to);
    },
    onPage(at){page=at;},
    onPosition(t){
      timeline.mark(page+t);
      if(active)active.clock.textContent=mediaTime(page+t,1);
    },
    onState({playing,pending}){
      if(!active)return;
      const {button,clock}=active;
      button.setAttribute('aria-pressed',String(playing));
      button.setAttribute('aria-busy',String(pending));
      button.querySelector('use').setAttribute('href',playing||pending?'#pauseIcon':'#playIcon');
      clock.hidden=!playing;
      if(!playing&&!pending)active=null;
    },
    onError(){notice('이 구간을 재생할 수 없어요. 다른 부분을 골라 보세요.');}
  });
  function begin(row,at){
    player.pause();
    active=row;
    page=at;
    const {from,to}=timeline.range;
    player.play(at,0,from,to);
  }
  function play(row){
    notice('');
    if(active?.button===row.button){player.pause();return;}
    const at=anchor??(row.at<fileEnd?row.at:0);
    begin(row,at);
  }
  function reset(duration,selection){
    player.close();
    fileEnd=duration;
    timeline.set(duration,selection);
    anchor=selection.from>0||selection.to<duration?selection.from:selection.page||null;
    timeline.mark(anchor??0);
    root.hidden=true;
  }
  window.addEventListener('pagehide',player.close);
  return {play,reset,close:player.close,selection:()=>({...timeline.range,page:anchor??0})};
}

function createTrackReview({tauri,preview,trackOption,onApply,save}){
  const el=id=>document.getElementById(id);
  const mic=el('mic'), format=el('format'), video=el('videoFormat'), review=el('reviewTracks');
  const dialog=el('trackReview'), list=el('reviewList'), notice=el('reviewStatus');
  const apply=el('applyTracks'), solo=el('onlyMic'), result=el('reviewResult');
  let file=null, accepted=false, afterApply=null, serial=0;
  const bar=el('reviewProgress'), stems=el('stems'), option=el('stemsOption');
  let savingStems=false, checking=0, action='';
  const scanning='전체 구간에서 마이크 소리가 겹치는지 확인하고 있어요…';
  function progress({payload}){
    if(!checking || checking!==payload?.id || !Number.isFinite(payload.value))return;
    bar.value=Math.max(0,Math.min(100,Math.floor(payload.value*100)));
    message(scanning+' '+bar.value+'%');
  }
  const keepSeparate=()=>accepted && format.value==='mkv' && extras.length>0 && savingStems;
  let extras=[];
  const invoke=(cmd,args)=>tauri.core.invoke(cmd,args);
  const multi=()=>file?.tracks.length>1 && mic.value!=='';
  const needsReview=()=>multi() && !accepted;
  const message=text=>{notice.textContent=text;notice.hidden=!text;};
  const timeline=el('reviewTimeline');
  const audition=createAudition(invoke,message,timeline);
  const descriptions={
    overlap:'마이크 소리가 겹쳐서 뺐어요.',
    candidate:'겹치는 소리를 찾지 못했어요. 직접 들어보세요.',
    unknown:'구분이 어려워요. 직접 들어보세요.',
    quiet:'소리가 거의 없어요.'
  };
  function refresh(busy){
    el('trackRow').hidden=!(file?.tracks.length>1);
    review.disabled=busy || !multi();
    if(format.value!=='mkv')savingStems=false;
    review.dataset.extras=extras.join(',');
    const text= !multi() ? '마이크를 먼저 선택하세요'
      : needsReview() ? '게임·음악 선택'
      : extras.length ? '마이크 + 트랙 '+extras.map(i=>i+1).join(', ')+(keepSeparate()?' · 편집용':'') : '마이크만';
    el('trackSummary').textContent=text;
    review.title=text;
  }
  function reset(info,previous){
    file=info;
    ++serial;
    // A saved track layout is useful for A/B playback, but must be reviewed
    // against this source again before any original track can be re-exported.
    extras=previous?.extras?.slice() || [];
    accepted=false;
    savingStems=false;
  }
  const selected=()=>Array.from(list.querySelectorAll('input:checked:not(:disabled)'),c=>Number(c.dataset.index));
  function summarize(){
    const ids=selected();
    const names=ids.map(i=>i+1).join(', ');
    option.hidden=!ids.length || format.value!=='mkv';
    if(option.hidden)stems.checked=false;
    result.textContent=!ids.length
      ? (video.checked?'영상과 처리한 마이크만 저장해요.':'처리한 마이크만 저장해요.')+' 다른 트랙의 게임 소리나 음악은 빠져요.'
      : stems.checked?'처리한 마이크와 선택한 트랙을 합쳐요. 편집용으로 처리한 마이크와 원본 트랙 '+names+'도 따로 남아요.'
      : '처리한 마이크와 트랙 '+names+'을 한 트랙으로 합쳐요.';
    solo.hidden=!ids.length;
    apply.textContent=ids.length?action:afterApply===save?'마이크만 저장':afterApply?'마이크만 미리보기':'마이크만 사용';
  }
  function trackRow(track,analysis){
    const {index,kind,at}=analysis;
    const row=document.createElement('div');
    row.className='reviewItem';
    row.dataset.kind=kind;
    const label=document.createElement('label');
    const input=document.createElement('input');
    input.type='checkbox';
    input.dataset.index=String(index);
    input.disabled=kind==='overlap';
    // Suggestions and old history never opt a user in to copying unprocessed audio.
    input.checked=accepted && !input.disabled && extras.includes(index);
    const caption=document.createElement('span'), name=document.createElement('strong');
    const hint=document.createElement('span');
    name.textContent=trackOption(track).text;
    name.title=name.textContent;
    hint.textContent=descriptions[kind];
    caption.append(name,hint);
    label.append(input,caption);
    const play=document.createElement('button');
    play.type='button';
    play.className='reviewPlay';
    play.setAttribute('aria-label','트랙 '+(index+1)+' 원본 듣기');
    play.setAttribute('aria-pressed','false');
    play.title='트랙 '+(index+1)+' 원본 듣기';
    play.innerHTML='<svg aria-hidden="true"><use href="#playIcon"/></svg>';
    const clock=document.createElement('span');
    clock.className='auditionTime';clock.hidden=true;
    play.onclick=()=>audition.play({button:play,index,at,clock});
    row.append(label,clock,play);
    return row;
  }
  function cancel(){
    if(checking){
      invoke('cancel_review',{id:checking}).catch(()=>{});
      checking=0;
    }
    ++serial;
    afterApply=null;
    audition.close();
  }
  async function open(direct=false,previewVideo=null){
    if(review.disabled || !multi() || dialog.open)return;
    preview.pause();
    audition.reset(file.duration,preview.selection());
    const token=++serial;
    const current=Number(mic.value);
    afterApply=direct?save:previewVideo;
    apply.disabled=true;
    action=direct?'저장 위치 선택':previewVideo?'영상 미리보기':'적용';
    apply.textContent=action;
    apply.hidden=true;
    checking=token;
    option.hidden=true;
    stems.checked=keepSeparate();
    bar.hidden=false;
    bar.removeAttribute('value');
    solo.hidden=false;
    solo.textContent=direct?'마이크만 저장':'마이크만 사용';
    list.replaceChildren();
    const lead='트랙 '+(current+1)+'의 키보드 소리를 '+(el('texture').checked?'바꿔요.':'줄여요.');
    el('reviewLead').textContent=lead+' 선택한 트랙은 그대로 합쳐요. 내 목소리나 키보드 소리가 들리면 선택하지 마세요.';
    result.textContent='마이크만 선택하면 다른 트랙의 게임 소리나 음악은 빠져요.';
    message(scanning);
    presentDialog(dialog);
    try{
      const rows=await invoke('review_tracks',{mic:current,id:token});
      if(token!==serial || !dialog.open)return;
      const others=file.tracks.filter(track=>track.index!==current);
      const byIndex=new Map(rows.map(row=>[row.index,row]));
      if(rows.length!==others.length)throw Error();
      const items=others.map(track=>{
        const row=byIndex.get(track.index);
        if(!row || !Object.hasOwn(descriptions,row.kind) || !Number.isFinite(row.at) || row.at<0)throw Error();
        return trackRow(track,row);
      });
      list.replaceChildren(...items);
      list.scrollTop=0;
      timeline.hidden=false;
      message('');
      checking=0;bar.hidden=true;
      apply.disabled=apply.hidden=false;
      summarize();
    }catch{
      if(token!==serial || !dialog.open)return;
      checking=0;bar.hidden=true;
      el('reviewLead').textContent=lead;
      message('다른 트랙을 확인하지 못했어요. 마이크만 저장하거나 창을 닫고 다시 시도해 주세요.');
      apply.hidden=true;
    }
  }
  function finish(ids){
    if(!dialog.open)return;
    const next=afterApply;
    savingStems=!!(ids.length && !option.hidden && stems.checked);
    extras=ids;
    accepted=true;
    cancel();
    dismissDialog(dialog,()=>{
      onApply();
      next?.();
    });
  }
  list.onchange=stems.onchange=summarize;
  review.onclick=()=>open();
  el('closeReview').onclick=()=>{cancel();dismissDialog(dialog);};
  dialog.oncancel=cancel;
  dialog.onclose=()=>{if(!dialog.open)cancel();};
  solo.onclick=()=>finish([]);
  apply.onclick=()=>finish(selected());
  return {reset,refresh,needsReview,open,progress,keepSeparate,selected:()=>extras.slice()};
}
