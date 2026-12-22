'use strict';

function originalSamples(raw){
  const rate=48000;
  const data=raw instanceof ArrayBuffer?raw:Array.isArray(raw)?Uint8Array.from(raw).buffer:null;
  if(!data?.byteLength || data.byteLength%2 || data.byteLength>rate*10*2)
    throw Error('선택한 트랙의 소리를 읽을 수 없어요.');
  const pcm=new Int16Array(data);
  const samples=new Float32Array(pcm.length);
  for(let i=0;i<pcm.length;i++)samples[i]=pcm[i]/32768;
  return samples;
}

function originalPage(raw,at,to){
  const samples=originalSamples(raw).subarray(0,Math.max(1,Math.round((to-at)*48000)));
  return {pcm:[samples],seconds:samples.length/48000};
}

function samplePeaks(samples,referencePeak){
  // Use the same normalized envelope as waveform.rs for pages already decoded.
  const bins=new Float32Array(220);
  for(let i=0;i<samples.length;i++){
    const n=Math.floor(i*220/samples.length);
    bins[n]=Math.max(bins[n],Math.abs(samples[i]));
  }
  const max=referencePeak||Math.max(...bins)||1;
  return Array.from(bins,x=>(x/max)**.65);
}

function createTrackPreview(tauri,reportError){
  const el=id=>document.getElementById(id);
  const panel=el('signal'), play=el('trackPlay'), seek=el('trackSeek');
  const info=el('waveInfo'), clock=el('trackClock'), fill=el('playedWidth'), trace=el('trace');
  const original=el('monitorA'), processed=el('monitorB'), monitorTracks=el('monitorTracks');
  let track=null, total=0, page=0, seconds=0, position=0;
  let current=null, decoded=null, pending=null, mix={texture:true,extras:[]};
  let intent=0, blocked=false, resumeSeek=false, retryOffset=null;
  const timeline=createTimeline(el('editorTimeline'),'editor',(_bounds,at,resume)=>show(at,player.active||resume),
    message=>reportError('듣기 구간을 바꿀 수 없어요.',message));
  const player=createChunkPlayer({
    load, onState:controls, onPosition:positionAt,
    onPage(at,data){
      if(at!==page || current!==data)display(at,data);
    },
    onError:error=>reportError('소리를 재생할 수 없어요.',error)
  });

  // Decode both channels together. Web Audio starts them at the same frame
  // and switches their gains, so toggling does not seek or restart playback.
  function load(at,to){
    if(current?.pcm && page===at && current.to===to)return current;
    if(decoded && decoded.at===at && decoded.to===to)return decoded.result;
    const args={mic:track,...mix,historyId:null,start:at};
    const result=tauri.core.invoke('compare_clip',args).then(raw=>{
      const n=Math.max(1,Math.round((to-at)*48000));
      const pcm=decodeAudioPair(raw,480000).map(part=>part.subarray(0,n));
      // A common visual scale makes a quieter processed channel look quieter.
      let peak=0;
      for(const part of pcm){
        for(let i=0;i<part.length;i++)peak=Math.max(peak,Math.abs(part[i]));
      }
      return {pcm,to,seconds:pcm[0].length/48000,shapes:pcm.map(part=>samplePeaks(part,peak))};
    });
    const entry=decoded={at,to,result};
    result.catch(()=>{if(decoded===entry)decoded=null;});
    return result;
  }
  function controls(){
    const starting=(player.active&&!player.playing)||!!pending?.resume;
    play.disabled=blocked || (!seconds && !starting && retryOffset===null);
    seek.disabled=blocked || !seconds;
    original.disabled=processed.disabled=blocked || track===null;
    play.setAttribute('aria-pressed',String(player.playing));
    play.setAttribute('aria-busy',String(starting));
    const label=retryOffset!==null?'다시 시도':starting?'불러오기 취소':player.playing?'일시 정지':
      processed.checked?'처리한 소리 듣기':'원본 듣기';
    play.setAttribute('aria-label',label);
    play.title=player.active || !seconds ? label : label+' · '+info.textContent;
    play.querySelector('use').setAttribute('href',player.active?'#pauseIcon':'#playIcon');
  }
  function positionAt(t){
    position=Math.max(0,Math.min(t,seconds));
    const fraction=seconds ? position/seconds : 0;
    panel.style.setProperty('--played',fraction*100+'%');
    panel.toggleAttribute('data-position',fraction>0 && fraction<1);
    fill.setAttribute('width',String(880*fraction));
    seek.value=String(position);
    timeline.mark(page+position);
    const text=position.toFixed(1);
    if(seek.getAttribute('aria-valuetext')!==text+'초'){
      seek.setAttribute('aria-valuetext',text+'초');
      clock.textContent='0:'+text.padStart(4,'0');
    }
  }
  function draw(){
    const peaks=current.shapes?.[processed.checked?1:0] ?? current.peaks;
    trace.setAttribute('d',peaks.map((p,i)=>{
      const h=Math.max(0,Math.min(1,p))*26;
      return 'M'+(i*4+2)+' '+(28-h).toFixed(2)+'V'+(28+h).toFixed(2);
    }).join(''));
  }
  function display(at,data,offset=0){
    const peaks=data.shapes?.[0] ?? data.peaks;
    if(peaks?.length!==220||!Number.isFinite(data.seconds)||data.seconds<=0)throw Error('파형을 읽을 수 없어요.');
    current=data;page=at;seconds=data.seconds;
    seek.max=String(seconds);
    draw();
    info.textContent=(at?mediaTime(at)+'부터 ':'처음 ')+Number(seconds.toFixed(2))+'초';
    renderTimeScale(el('mainTicks'),seconds,at);
    panel.classList.remove('waiting');
    positionAt(offset);controls();
  }
  function pause(){
    ++intent;resumeSeek=false;player.pause();
    if(pending?.resume){pending.resume=false;controls();}
  }
  async function show(at,resume=false,offset=0){
    pause();
    const request=pending={resume,offset};
    page=at;seconds=0;current=null;retryOffset=null;
    positionAt(0);timeline.mark(page+offset);controls();
    trace.removeAttribute('d');
    if(track===null){pending=null;return;}
    panel.classList.remove('unavailable');
    panel.classList.add('waiting');
    info.textContent='파형 읽는 중';
    const {to}=timeline.range;
    try{
      // setTrack and setMix can run in the same task. Only request the
      // resulting selection, not the old file's remembered mix.
      await Promise.resolve();
      if(pending!==request)return;
      const cold=!processed.checked && !mix.extras.length && !resume &&
        (to-at>=10 || (at===0 && to===total));
      const data=cold ? await tauri.core.invoke('waveform',at?{mic:track,start:at}:{mic:track})
        : await load(at,to);
      if(pending!==request)return;
      display(at,data,offset);
      pending=null;
      if(request.resume && !blocked)start();
    } catch(error){
      if(pending!==request)return;
      pending=null;
      retryOffset=offset;
      info.textContent=String(error?.message||error||'소리를 재생할 수 없어요.');
      panel.classList.add('unavailable');
      controls();
    }
  }
  function listen(){
    player.channel(processed.checked?1:0);
    if(current?.pcm)draw();
    else if(!player.active)show(page,!!pending?.resume,pending?.offset??retryOffset??position);
    controls();
  }
  original.onchange=processed.onchange=listen;
  function invalidate(){
    const resume=player.active || !!pending?.resume;
    pause();cancelDrag();
    decoded=null;
    if(track!==null)show(page,resume,pending?.offset??retryOffset??position);
  }
  function setMix({texture,extras,trackCount}){
    const label=extras.length?'마이크 + 트랙 '+extras.map(i=>i+1).join(', '):trackCount>1?'마이크만':'';
    if(monitorTracks.textContent!==label){
      monitorTracks.textContent=monitorTracks.title=label;
    }
    if(texture===mix.texture && extras.join(',')===mix.extras.join(','))return;
    mix={texture,extras:extras.slice()};
    invalidate();
  }
  function start(){
    if(play.disabled || player.active)return;
    const {from,to}=timeline.range;
    if(position>=seconds && seconds<10)player.play(from,0,from,to);
    else player.play(page,position,from,to);
  }
  play.onclick=()=>{
    if(retryOffset!==null)show(page,true,retryOffset);
    else if(player.active || pending?.resume)pause();
    else start();
  };
  function move(value,resume=player.active){
    pause();positionAt(value);
    if(resume && position<seconds)start();
  }
  const cancelDrag=bindWaveSelection(seek.parentElement,timeline,
    ()=>!seek.disabled?{start:page,seconds,epoch:intent}:null,move,player);
  seek.oninput=()=>{
    const value=Number(seek.value);
    if(player.active){pause();resumeSeek=true;}
    positionAt(value);
  };
  seek.onchange=()=>{
    const resume=resumeSeek;
    resumeSeek=false;
    if(resume && position<seconds)start();
  };
  seek.onpointercancel=()=>{resumeSeek=false;};
  seek.onkeydown=e=>{
    if(e.altKey||e.metaKey||e.ctrlKey)return;
    if(e.code==='Space'){
      e.preventDefault();
      if(!e.repeat)play.click();
      return;
    }
    const step=e.shiftKey?1:.1;
    const dest={Home:0,End:seconds,ArrowLeft:position-step,ArrowDown:position-step,
      ArrowRight:position+step,ArrowUp:position+step}[e.key];
    if(dest!==undefined){e.preventDefault();move(dest);}
  };
  function setTrack(mic,duration,keepRange){
    pause();cancelDrag();
    const old=keepRange && total===duration && track!==null ? selection():null;
    track=mic;total=duration;decoded=null;
    original.checked=true;player.channel(0);
    timeline.set(total,old);
    show(old?.page??0,false,old?position:0);
  }
  function selection(){return {...timeline.range,page};}
  function restore(next){
    if(track===null || !next)return;
    const old=selection();
    if(old.from===next.from && old.to===next.to && old.page===next.page)return;
    timeline.set(total,next);
    show(next.page);
  }
  window.addEventListener('pagehide',()=>{pending=null;player.close();current=decoded=null;});
  return {pause,setTrack,setMix,invalidate,selection,restore,setBusy(busy){
    blocked=busy;timeline.disable(busy);
    if(busy)pause();
    controls();
  }};
}
