'use strict';

// The overview always represents the whole file. Waveform coordinates are
// relative to one decoded page. Only committed changes trigger a decoder.
function mediaTime(seconds, precision=2) {
  const units = 10**precision;
  const n = Math.round(seconds*units), s = Math.floor(n/units);
  const pad = x=>String(x).padStart(2,'0');
  const tail = n%units ? '.'+String(n%units).padStart(precision,'0').replace(/0+$/,'') : '';
  return (s>=3600 ? pad(Math.floor(s/3600))+':' : '')+pad(Math.floor(s/60)%60)+':'+pad(s%60)+tail;
}

function parseMediaTime(text) {
  const parts=text.trim().split(':');
  if(!/^\d+(:\d{1,2}){0,2}(\.\d{1,3})?$/.test(text.trim()) || parts.slice(1).some(n=>Number(n)>=60))return NaN;
  return parts.reduce((seconds,value)=>seconds*60+Number(value),0);
}

function createTimeline(root, prefix, onChange, warn) {
  const slider = document.createElement('div');
  slider.className='timeline';
  slider.innerHTML=
    '<input type="text" class="timeBox" spellcheck="false" maxlength="15" aria-label="듣기 시작 시간" title="듣기 시작 시간">'+
    '<div class="rangeRail" role="group" aria-label="전체 파일에서 듣고 싶은 구간 선택">'+
      '<div class="rangeBand"></div><div class="rangeCursor"></div>'+
      '<div class="rangeHandle" data-edge="from" role="slider" aria-label="시작 시간" tabindex="0"></div>'+
      '<div class="rangeHandle" data-edge="to" role="slider" aria-label="끝 시간" tabindex="0"></div>'+
      '<span class="rangeTip" hidden></span>'+
    '</div>'+
    '<input type="text" class="timeBox" spellcheck="false" maxlength="15" aria-label="듣기 끝 시간" title="듣기 끝 시간">'+
    '<button type="button" class="rangeReset" title="구간 선택 해제" aria-label="파일 전체로 되돌리기">전체</button>';
  root.append(slider);
  const [left,right]=slider.querySelectorAll('input');
  left.id=prefix+'Start'; right.id=prefix+'End';
  const rail=slider.querySelector('.rangeRail'), tip=slider.querySelector('.rangeTip');
  const handles=slider.querySelectorAll('.rangeHandle'), reset=slider.querySelector('button');
  const hint='드래그해서 구간 선택 · 양끝을 끌어 길이 조절 · 가운데를 끌어 이동';
  rail.title=hint;
  let duration=0, from=0, to=0, blocked=false, drag=null, keyboard=null;
  const minSpan=()=>Math.min(.05,duration);
  const clamp=(v,lo,hi)=>Math.min(hi,Math.max(lo,v));
  const rounded=v=>v>=duration-.005 ? duration : clamp(Math.round(v*100)/100,0,duration);
  const pct=x=>100*x/(duration||1)+'%';
  function paint(a=from,b=to){
    slider.style.setProperty('--from',pct(a));
    slider.style.setProperty('--to',pct(b));
    const whole=a===0 && b===duration;
    slider.classList.toggle('whole',whole);
    reset.disabled=whole || blocked;
    left.value=mediaTime(a); right.value=mediaTime(b);
    for(const [i,h] of handles.entries()){
      h.setAttribute('aria-valuemin',i?a+minSpan():0);
      h.setAttribute('aria-valuemax',i?duration:b-minSpan());
      h.setAttribute('aria-valuenow',i?b:a);
      h.setAttribute('aria-valuetext',i?right.value:left.value);
    }
  }
  function cancel(){
    if(drag && rail.hasPointerCapture(drag.id))rail.releasePointerCapture(drag.id);
    keyboard=null;drag=null;tip.hidden=true;rail.classList.remove('grabbing');paint();
  }
  function commit(a,b,at=a,resume=false){
    if(blocked || !duration)return;
    from=clamp(a,0,duration-minSpan());
    to=clamp(b,from+minSpan(),duration);
    paint();
    onChange({from,to},clamp(at,from,to-minSpan()),resume);
  }
  function choose(a,b,resume){
    const lo=Math.min(a,b), hi=Math.max(a,b);
    commit(rounded(lo),hi>=duration ? duration : rounded(hi),rounded(lo),resume);
  }
  function shift(edge,value){
    if(edge==='from')return [clamp(value,0,to-minSpan()),to];
    return [from,clamp(value,from+minSpan(),duration)];
  }
  for(const [i,h] of handles.entries()){
    const box=i?right:left;
    box.onfocus=()=>box.select();
    box.onchange=()=>{
      let value=parseMediaTime(box.value);
      if(Math.abs(duration-value)<.005)value=duration;
      if(!Number.isFinite(value) || value<0 || value>duration || (i?value-from:to-value)<minSpan()-1e-7){
        paint();warn('시간을 확인해 주세요. 시작은 끝보다 빨라야 해요.');return;
      }
      if(value!==(i?to:from))commit(...shift(h.dataset.edge,value));
      else paint();
    };
    box.onkeydown=e=>{
      if(e.key==='Escape'){e.preventDefault();e.stopPropagation();paint();box.blur();}
      if(e.key==='Enter'){e.preventDefault();box.blur();}
    };
    h.onkeydown=e=>{
      if(blocked || !duration)return;
      const step=e.shiftKey?1:.1;
      const value=keyboard?.[i]??(i?to:from);
      const dest={ArrowRight:value+step,ArrowUp:value+step,ArrowLeft:value-step,ArrowDown:value-step,Home:0,End:duration}[e.key];
      if(dest===undefined)return;
      e.preventDefault();
      // A held key updates the overlay only. Decode once when released.
      keyboard=shift(h.dataset.edge,clamp(Math.round(dest*1000)/1000,0,duration));
      paint(...keyboard);
    };
    h.onkeyup=h.onblur=()=>{
      if(!keyboard)return;
      const bounds=keyboard; keyboard=null;
      commit(...bounds);
    };
  }
  reset.onclick=()=>commit(0,duration);
  function point(e){
    const rect=rail.getBoundingClientRect();
    return clamp((e.clientX-rect.left)/Math.max(1,rect.width),0,1)*duration;
  }
  function hover(t,text=mediaTime(t)){
    tip.textContent=text;
    tip.style.left='clamp(0px,'+pct(t)+',100%)';
    tip.hidden=false;
  }
  rail.onpointerdown=e=>{
    if(e.button!==0||blocked||!duration||drag)return;
    e.preventDefault();
    const t=point(e);
    const edge=e.target.dataset.edge;
    const inside=e.target.classList.contains('rangeBand')&&(from>0||to<duration);
    drag={id:e.pointerId,x:e.clientX,t,mode:edge || (inside&&!e.shiftKey?'move':'new'),moved:false};
    rail.setPointerCapture(e.pointerId);
    rail.classList.add('grabbing');
    hover(t);
  };
  rail.onpointermove=e=>{
    if(blocked||!duration)return;
    const t=point(e);
    if(!drag){hover(t);return;}
    if(e.pointerId!==drag.id)return;
    if(!drag.moved && Math.abs(e.clientX-drag.x)<3)return;
    drag.moved=true;
    let a,b;
    if(drag.mode==='move'){
      a=clamp(rounded(from+t-drag.t),0,duration-(to-from));
      b=Math.min(duration,a+(to-from));
    } else if(drag.mode==='new'){
      a=clamp(rounded(Math.min(t,drag.t)),0,duration-minSpan());
      b=clamp(rounded(Math.max(t,drag.t)),a+minSpan(),duration);
    } else {
      // Keep the grab point stable even for subpixel spans in long files.
      const base=drag.mode==='from'?from:to;
      const delta=(e.clientX-drag.x)*duration/Math.max(1,rail.getBoundingClientRect().width);
      [a,b]=shift(drag.mode,rounded(base+delta));
    }
    drag.result=[a,b];
    paint(a,b);hover(t,mediaTime(b-a));
  };
  rail.onpointerup=e=>{
    if(!drag||e.pointerId!==drag.id)return;
    rail.onpointermove(e);
    const {mode,result,t}=drag;
    cancel();
    if(result)commit(...result);
    else if(mode==='new'||mode==='move'){
      if(mode==='move')commit(from,to,rounded(t));
      else if(t<from||t>=to)commit(0,duration,rounded(t));
      else commit(from,to,rounded(t));
    }
  };
  rail.onlostpointercapture=rail.onpointercancel=()=>{if(drag)cancel();};
  rail.onpointerleave=()=>{if(!drag)tip.hidden=true;};
  return {
    set(length,bounds){
      cancel();
      duration=length; from=bounds?.from??0; to=bounds?.to??length;
      paint();
    },
    get range(){return {from,to};},
    choose,
    mark(at){slider.style.setProperty('--at',pct(clamp(at,0,duration)));},
    disable(value){
      blocked=value;
      if(value)cancel();
      left.disabled=right.disabled=value;
      for(const h of handles)h.tabIndex=value?-1:0;
      slider.inert=value;
      reset.disabled=value||(from===0&&to===duration);
    }
  };
}

// A click seeks within the page. Dragging draws a finer selection on the
// waveform. Shift-drag keeps the native scrub gesture in the editor.
function bindWaveSelection(surface, timeline, getPage, seek, player) {
  const shade=document.createElement('div');
  shade.className='waveSelection';shade.hidden=true;
  surface.append(shade);
  let drag;
  function cancel(){drag=null;shade.hidden=true;}
  surface.addEventListener('pointerdown',e=>{
    if(!getPage() || e.button!==0 || drag || (e.shiftKey && e.target.type==='range'))return;
    e.preventDefault();
    const rect=surface.getBoundingClientRect();
    const x=Math.max(0,Math.min(1,(e.clientX-rect.left)/rect.width));
    // Freeze the visible page even when a drag crosses a playback boundary.
    const resume=player.active;
    if(resume)player.pause();
    drag={id:e.pointerId,x,rect,page:getPage(),resume};
    surface.setPointerCapture(e.pointerId);
  },true);
  function move(e){
    if(e.pointerId!==drag?.id)return;
    const {x,rect,page}=drag;
    const y=Math.max(0,Math.min(1,(e.clientX-rect.left)/rect.width));
    if(Math.abs(y-x)*rect.width<4){shade.hidden=true;drag.selection=null;return;}
    const a=Math.min(x,y), b=Math.max(x,y);
    drag.selection=[page.start+a*page.seconds,page.start+b*page.seconds];
    shade.hidden=false;
    shade.style.left=a*100+'%';shade.style.width=(b-a)*100+'%';
    shade.textContent=mediaTime((b-a)*page.seconds);
  }
  surface.addEventListener('pointermove',move);
  surface.addEventListener('pointerup',e=>{
    if(e.pointerId!==drag?.id)return;
    move(e);
    const {x,page,selection,resume}=drag;cancel();
    const current=getPage();
    if(!current||current.epoch!==page.epoch||current.start!==page.start)return;
    if(selection)timeline.choose(...selection,resume);
    else seek(x*page.seconds,resume);
  });
  surface.addEventListener('lostpointercapture',cancel);
  surface.addEventListener('pointercancel',cancel);
  surface.title='클릭해서 이동 · 드래그해서 구간 선택';
  return cancel;
}
