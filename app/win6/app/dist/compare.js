'use strict';

// Both the built-in example and a clip from the user's recording arrive as
// consecutive mono PCM16 planes, original first. A live monitor can add a residual.
function decodeAudioPair(raw, maxFrames) {
  return decodePlanes(raw,maxFrames,2);
}
function decodePlanes(raw,maxFrames,channels) {
  const stride=2*channels;
  const bytes = raw instanceof ArrayBuffer ? raw : Array.isArray(raw) ? Uint8Array.from(raw).buffer : null;
  if(!bytes || !bytes.byteLength || bytes.byteLength%stride || bytes.byteLength>maxFrames*stride) throw Error('소리를 불러오지 못했어요.');
  const frames = bytes.byteLength/stride;
  return Array.from({length:channels},(_,i) => Float32Array.from(new Int16Array(bytes,i*frames*2,frames),n=>n/32768));
}

function renderTimeScale(elt,seconds,at=0) {
  const nearest=Math.round(seconds);
  const steps=at>0 ? (seconds>=5 ? 4 : 2) : nearest>=1 && nearest<=6 && Math.abs(seconds-nearest)<.01 ? nearest : 5;
  const digits=seconds<1 ? 2 : 1;
  elt.replaceChildren();
  for(let i=0; i<=steps; i++) {
    const node=document.createElement('span');
    node.textContent=at>0 ? mediaTime(at+seconds*i/steps) : Number((seconds*i/steps).toFixed(digits))+'s';
    elt.append(node);
  }
}

function createComparison(tauri) {
  const $ = id => document.getElementById(id);
  const dialog = $('comparison'), waveView = $('waveView'), freqView = $('frequencyView');
  const play = $('comparePlay'), loop = $('compareLoop'), seek = $('sampleSeek');
  const sr = 48000;
  let request=null, audio=null, serial=0, start=0, frequency=false;
  let position=0, repeating=false, noticeTimer, resumeSeek=false;
  const press = (el, value) => el.setAttribute('aria-pressed', String(value));
  const timeline=createTimeline($('compareTimeline'),'clip',(_bounds,at,resume)=>load(at,player.active||resume),tip);
  const player=createChunkPlayer({
    load:(at,to)=>audio && at===start ? audio : readPage(at,to),
    onPosition:setPosition, onState:updatePlayer,
    onPage(at,data){if(data!==audio)present(at,data);},
    onError:error=>tip(error?.message || String(error) || '소리를 재생할 수 없어요.')
  });
  const tenths = t => '0:' + (Math.floor(t * 10 + .00001) / 10).toFixed(1).padStart(4,'0');
  function playhead(t) {
    const value=Math.round(t*10)/10;
    if(value<60)return tenths(value);
    const text=mediaTime(value,1);
    return text.includes('.')?text:text+'.0';
  }
  const db = x => x <= -119.99 ? '−∞' : (Math.abs(x)<.05 ? 0 : x).toFixed(1).replace('-', '−');
  function tip(text) {
    clearTimeout(noticeTimer);
    $('compareNotice').textContent = text;
    $('compareNotice').hidden = false;
    noticeTimer = setTimeout(() => $('compareNotice').hidden = true, 3000);
  }
  function fill(slider, value) {
    slider.value = String(value);
    slider.style.setProperty('--fraction', String(Number(slider.value) / (Number(slider.max) || 1)));
  }
  function setPosition(value) {
    position = Math.max(0, Math.min(audio?.seconds || 0, value));
    fill(seek, position);
    timeline.mark(start+position);
    const total = audio?.seconds || 0;
    // Long selections span multiple pages. Show the absolute playhead instead
    // of making a page length look like the end of the whole selection.
    const {from,to}=timeline.range;
    $('clipClock').textContent = to-from>10 ? playhead(start+position) : tenths(position)+' / '+tenths(total);
    seek.setAttribute('aria-valuetext', position.toFixed(1) + '초');
    waveView.toggleAttribute('data-pos', position > 0 && position < total);
    waveView.style.setProperty('--cursor', (position / (total || 1) * 100) + '%');
  }
  function updatePlayer({playing,pending}) {
    press(play,playing);
    play.setAttribute('aria-busy',String(pending));
    play.setAttribute('aria-label',pending?'불러오기 취소':playing?'일시 정지':'재생');
    play.querySelector('use').setAttribute('href',playing||pending?'#pauseIcon':'#playIcon');
  }
  function stop(){player.pause();}
  const choices = ['listenA','listenB','listenC'].map($);
  let selected=1;
  const shown = () => selected===2 ? 2 : 1;
  function listen(index) {
    if(index===2 && !audio?.pcm[2])return;
    selected=index;
    choices.forEach((button,i)=>press(button,i===index));
    player.channel(index);
    if(audio){describe();draw();}
  }
  function begin(){
    if(!audio || player.active)return;
    const {from,to}=timeline.range;
    if(position>=audio.seconds && audio.seconds<10)player.play(from,0,from,to,repeating);
    else player.play(start,position,from,to,repeating);
  }
  function move(value,resume=player.active){
    stop();setPosition(value);
    if(resume && position<audio.seconds)begin();
  }
  function surface(id) {
    const el = $(id), ratio = devicePixelRatio || 1;
    const w = el.clientWidth, h = el.clientHeight;
    el.width = Math.round(w * ratio); el.height = Math.round(h * ratio);
    const c = el.getContext('2d');
    c.scale(ratio,ratio);
    return {c,w,h};
  }
  function draw() {
    if (!audio || !dialog.open) return;
    const css = getComputedStyle(dialog);
    const color = name => css.getPropertyValue('--' + name).trim();
    const traces = [color('trace-a'),color('trace-b')];
    if (!frequency) {
      // One scale for both signals. This affects the drawing only, never playback.
      const scale = Math.max(.0001, Math.pow(10, Math.max(audio.stats[0].peak,audio.stats[shown()].peak) / 20));
      for (const [i, data] of [audio.pcm[0],audio.pcm[shown()]].entries()) {
        const {c,w,h} = surface(i ? 'graphB' : 'graphA');
        const count = Math.max(1, Math.floor(w / 2.15));
        c.fillStyle = color('grid'); c.fillRect(0, h/2-.5, w, 1);
        c.beginPath(); c.lineWidth = 1.5; c.lineCap = 'round'; c.strokeStyle = traces[i];
        for (let b=0; b<count; b++) {
          const last = Math.floor((b+1)*data.length/count);
          let hi=0, lo=0;
          for(let k=Math.floor(b*data.length/count);k<last;k++){
            hi = Math.max(hi,data[k]); lo = Math.min(lo,data[k]);
          }
          const x=(b+.5)*w/count;
          if (hi===lo) continue;
          c.moveTo(x,h/2-hi*(h-3)/2/scale);
          c.lineTo(x,h/2-lo*(h-3)/2/scale);
        }
        c.stroke();
      }
      return;
    }
    const {c,w,h} = surface('spectrum');
    const left=w>415?34:28, right=w-4, top=9, bottom=h-(w>415?26:20);
    const x = frac => left+(right-left)*frac;
    const y = level => top+(bottom-top)*Math.min(1,Math.max(0,-level/100));
    c.font=(w>415?'12px':'10px')+' -apple-system, system-ui, sans-serif'; c.textAlign='right';c.textBaseline='middle';
    c.fillStyle=color('muted');
    for(const amount of [0,-25,-50,-75,-100]){
      c.fillText(String(amount),left-6,y(amount));
      c.beginPath(); c.moveTo(left,y(amount)); c.lineTo(right,y(amount));
      c.lineWidth=1; c.strokeStyle=color('grid'); c.stroke();
    }
    for(const hz of w<230 ? [40,1000,20000] : [40,100,500,2000,8000,20000]){
      c.textAlign=hz===40?'left':hz===20000?'right':'center';
      c.fillText(hz>=1000 ? hz/1000+'k'+(hz===20000 && w>415?' Hz':'') : hz+'',x(Math.log(hz/40)/Math.log(500)),bottom+(w>415?17:12));
    }
    for(const [i, stats] of [audio.stats[0],audio.stats[shown()]].entries()){
      c.beginPath();
      stats.spectrum.forEach((v,k) => c.lineTo(x((k+.5)/stats.spectrum.length),y(v)));
      c.strokeStyle=traces[i]; c.lineWidth=i?1.9:1.5; c.lineJoin='round'; c.stroke();
    }
  }
  function view(spectrum) {
    frequency = spectrum;
    press($('frequencyTab'), spectrum); press($('waveTab'), !spectrum);
    waveView.hidden = !audio || spectrum; freqView.hidden = !audio || !spectrum;
    draw();
  }
  function describe() {
    const a=audio.stats[0], b=audio.stats[shown()];
    const name=selected===2?'줄어든 소리':$('listenBName').textContent;
    for(const id of ['sampleB','spectrumB','overallB','bandB']) $(id).textContent=name;
    $('sampleB').title=selected===2?$('listenC').title:$('compareName').title;
    [a,b].forEach((s,i)=>{
      $('metrics'+(i?'B':'A')).textContent = 'RMS ' + db(s.rms) + '   ·   피크 ' + db(s.peak) + ' dBFS';
    });
    renderTimeScale($('waveTicks'),audio.seconds,start);
    const overall=$('overall').tBodies[0], bands=$('levels').tBodies[0];
    overall.replaceChildren();
    bands.replaceChildren();
    function insert(body, label, v, u) {
      const row=body.insertRow();
      const difference=u-v;
      const measurable=Math.min(u,v)>-119.99;
      const delta=measurable ? (difference>=.05?'+':'')+db(difference) : '—';
      for(const text of [label,db(v),db(u),delta]) row.insertCell().textContent=text;
      const last=row.cells[3];
      if(!measurable || Math.abs(difference)<.05) last.classList.add('unchanged');
      if(measurable) last.title=(difference>0?'+':'')+difference.toFixed(3)+' dB';
    }
    insert(overall,'RMS',a.rms,b.rms);
    insert(overall,'피크',a.peak,b.peak);
    ['0–250 Hz','250–2k','2k–8k','8k–24k'].forEach((band,i)=>{
      insert(bands,band,a.bands[i],b.bands[i]);
    });
  }
  const enableAudio = enable => {
    for(const el of [play,loop,seek,...choices]) el.disabled=!enable;
  };
  function navigation(){
    const {from,to}=timeline.range;
    $('previousClip').disabled=start<=from;
    $('nextClip').disabled=start+10>=to;
  }
  async function readPage(at,to){
    const {mic,extras,texture,historyId}=request;
    const includeRemoved=!historyId;
    const raw=await tauri.core.invoke('compare_clip',{mic,extras,texture,historyId,start:at,includeRemoved});
    const count=Math.max(1,Math.round((to-at)*sr));
    const pcm=decodePlanes(raw,sr*10,includeRemoved?3:2).map(samples=>samples.subarray(0,count));
    return {pcm,seconds:pcm[0].length/sr,stats:pcm.map(analyzeClip)};
  }
  function present(at,data){
    start=at; audio=data;
    navigation();seek.max=String(audio.seconds);
    $('compareLoading').hidden=true;
    describe();setPosition(0);enableAudio(true);view(frequency);
  }
  async function load(at,resume=false){
    const token=++serial;
    resumeSeek=false;
    hoverTime.hidden=true;
    stop();
    audio=null;
    start=Math.max(timeline.range.from,at);
    navigation();setPosition(0);
    view(frequency); enableAudio(false);
    $('compareError').hidden=true; $('compareLoading').hidden=false;
    const {mic,extras,texture,historyId}=request;
    $('listenC').hidden=!!historyId;
    const label = historyId ? '저장본' : '처리 후';
    $('listenBName').textContent = $('sampleB').textContent = $('spectrumB').textContent = label;
    $('overallB').textContent = $('bandB').textContent = label;
    const tracks = '마이크 '+(mic+1)+(extras.length?' · 함께 듣는 트랙 '+extras.map(i=>i+1).join(', '):'');
    const settings = (historyId ? request.format.toUpperCase()+' · ' : '') + '키보드 소리 ' + (texture?'바꾸기':'줄이기');
    $('compareName').textContent = request.name;
    $('compareName').title = [request.name,tracks,settings,historyId && request.output].filter(Boolean).join('\n');
    $('sampleB').title=settings;
    $('waveView').querySelector('.keyA').title=tracks;
    try {
      const data=await readPage(start,timeline.range.to);
      if(token!==serial)return;
      present(start,data);
      if(resume && dialog.open)begin();
    } catch(err) {
      if(token!==serial)return;
      audio=null; enableAudio(false); view(frequency);
      $('compareLoading').hidden=true;
      $('compareErrorText').textContent=String(err?.message || err || '이 구간의 소리를 불러오지 못했어요.');
      $('compareError').hidden=false;
      $('previewInstead').hidden=!historyId;
    }
  }
  function open(params) {
    request=params; frequency=false; repeating=false;
    timeline.set(params.duration,params.selection);
    $('hoverTime').hidden=true;
    $('compareNotice').hidden=true;
    press(loop,false); audio=null; listen(1);
    presentDialog(dialog);
    load(params.selection?.page??0);
  }
  function stopComparison(){
    ++serial;
    stop();
  }
  $('compareClose').onclick=()=>{stopComparison();dismissDialog(dialog);};
  dialog.addEventListener('cancel',stopComparison);
  dialog.addEventListener('close',()=>{
    if(dialog.open)return;
    ++serial;
    player.close();
    request?.onReturn?.({...timeline.range,page:start});
    audio=null;request=null;
    clearTimeout(noticeTimer);
    for(const id of ['graphA','graphB','spectrum']) $(id).width=0;
    if(document.activeElement===document.body)focusAfterNavigation($('compareOpen'));
  });
  $('retryCompare').onclick=()=>load(start);
  $('previewInstead').onclick=()=>{request.historyId=null;load(start);};
  $('previousClip').onclick=()=>load(start-10);
  $('nextClip').onclick=()=>load(start+10);
  $('frequencyTab').onclick=()=>view(true); $('waveTab').onclick=()=>view(false);
  choices.forEach((button,i)=>button.onclick=()=>listen(i));
  play.onclick=()=>player.active?stop():begin();
  loop.onclick=()=>{
    const wasPlaying=player.active;
    if(wasPlaying)stop();
    repeating=!repeating;press(loop,repeating);
    if(wasPlaying)begin();
  };
  const hoverTime = $('hoverTime');
  function previewTime(e) {
    if (!audio || seek.disabled) return;
    const rect=seek.getBoundingClientRect();
    const inset=parseFloat(getComputedStyle(seek).getPropertyValue('--knob'))/2;
    const pixels=Math.max(1,rect.width-inset*2);
    const x=Math.max(0,Math.min(pixels,e.clientX-rect.left-inset));
    const {from,to}=timeline.range;
    const t=x/pixels*audio.seconds;
    hoverTime.textContent=to-from>10 ? playhead(start+t) : tenths(Math.round(t*10)/10);
    hoverTime.style.left=Math.max(26,Math.min(rect.width-26,x+inset))+'px';
    hoverTime.hidden=false;
  }
  seek.onpointermove=seek.onpointerdown=previewTime;
  seek.onpointerleave=seek.onpointercancel=seek.onpointerup=()=>{hoverTime.hidden=true;};
  seek.onkeydown=e=>{
    if(!audio || !['ArrowLeft','ArrowRight'].includes(e.key))return;
    e.preventDefault();
    move(position+(e.key==='ArrowLeft'?-1:1)*(e.shiftKey?1:.1));
  };
  seek.oninput=()=>{
    const value=Number(seek.value);
    resumeSeek=resumeSeek||player.active;
    stop(); setPosition(value);
  };
  seek.onchange=()=>{
    if(resumeSeek && audio && position<audio.seconds) begin();
    resumeSeek=false;
  };
  for(const area of document.querySelectorAll('.audioGraph')){
    const cancelDrag=bindWaveSelection(area,timeline,()=>audio&&dialog.open?{start,seconds:audio.seconds,epoch:serial}:null,move,player);
    dialog.addEventListener('close',cancelDrag);
  }
  dialog.addEventListener('keydown',e=>{
    if(e.altKey||e.ctrlKey||e.metaKey||e.target.classList.contains('timeBox')||!audio)return;
    if(e.code==='KeyC' && !audio.pcm[2])return;
    if(['KeyA','KeyB','KeyC','Space'].includes(e.code)){
      e.preventDefault();
      if(e.repeat)return;
      if(e.code==='Space')play.click(); else listen(['KeyA','KeyB','KeyC'].indexOf(e.code));
    }
  });
  document.addEventListener('visibilitychange',()=>{if(document.hidden&&player.active)stop();});
  new ResizeObserver(draw).observe($('analysisBody'));
  new MutationObserver(draw).observe(document.documentElement,{attributes:true,attributeFilter:['data-color']});
  return {open};
}
