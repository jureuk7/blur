'use strict';

function createPersonalModel({tauri,visibleName,onChange,onCancel}){
  const $=id=>document.getElementById(id),invoke=(name,args)=>tauri.core.invoke('personal_'+name,args);
  const form=$('personalSetup'),prefs=$('generalSettings'),back=$('settingsBack');
  const train=$('modelTrain'),name=$('modelName'),toggle=$('personalEnable');
  const confirm=$('modelConfirm'),summary=$('personalState'),next=$('modelNext');
  const [inputStep,...steps]=Array.from($('modelSteps').children),rows=[];
  const tryModel=$('modelTry'),returnToReview=$('modelReturn'),match=$('modelMatch');
  const micSetup=$('micSetup'),sampleDevice=$('sampleDevice');
  const channel=createCaptureChannel(invoke);
  const mic=createMicrophonePicker({invoke,channel,refresh,changed(){
    stop();note();
    if(rows[index])sampleError(rows[index]);
  }});
  let status=null,busy=false,scroll=0,index=0,comparing=false,retaking=null,fromWelcome=false;
  const currentRow=()=>index===2&&!comparing?null:rows[index];
  let context,playing,ticket=0,frame=0;
  const errorText=e=>String(e?.message||e||'다시 시도해 주세요.');
  function note(text='',error=false){
    const out=form.hidden?$('personalNotice'):$('modelError');
    if(form.hidden){
      // Replace the standing OBS reminder with the acknowledgement in the
      // same row. Two simultaneous restart instructions look like two tasks.
      const manage=$('personalManage'),hint=manage.firstElementChild;
      const inline=!!text&&!error&&!manage.hidden;
      hint.hidden=inline;
      if(inline)hint.after(out);
      else if(manage.contains(out))manage.after(out);
    }
    out.hidden=!text;
    out.textContent=text;
    out.toggleAttribute('data-error',error);
  }
  function sampleError(row,text=''){
    row.error.hidden=!text;
    row.error.textContent=text;
  }
  const recorder=createSampleRecorder({invoke,channel,accept:setClip,refresh,lock,showError:sampleError});
  function stop(){
    ++ticket;
    cancelAnimationFrame(frame);
    if(!playing)return;
    const {button,sources}=playing;
    for(const {node,gain,started} of sources){
      node.onended=null;
      if(started)node.stop();
      node.disconnect();
      gain.disconnect();
    }
    button.querySelector('use').setAttribute('href','#playIcon');
    button.querySelector('span').textContent='들어보기';
    button.setAttribute('aria-pressed','false');
    button.removeAttribute('aria-busy');
    playing=null;
  }
  async function listen(row,button){
    const pause=playing?.button===button;
    stop();
    if(pause||busy||recorder.row)return;
    if(!row.buffer){prepare(row);return;}
    const request=ticket;
    playing={row,button,sources:[]};
    button.setAttribute('aria-busy','true');
    note();
    try{
      await context.resume();
      if(request!==ticket)return;
      // Start all versions on one Web Audio clock. Model changes fade
      // between those sources without restarting playback or jumping back.
      const buffers=row.versions?Object.values(row.versions):[row.buffer];
      for(const buffer of buffers){
        const node=context.createBufferSource(),gain=context.createGain();
        node.buffer=buffer;
        gain.gain.value=buffer===row.buffer?1:0;
        node.connect(gain);
        gain.connect(context.destination);
        playing.sources.push({node,gain});
      }
      playing.sources[0].node.onended=()=>{if(request===ticket){stop();row.region.progress(0);}};
      const duration=row.buffer.duration;
      const offset=+row.region.seek.value>=duration-.001?0:+row.region.seek.value;
      const when=context.currentTime+.012,origin=when-offset;
      function tick(){
        if(request!==ticket)return;
        const t=Math.min(duration,Math.max(0,context.currentTime-origin));
        row.region.progress(t);
        button.style.setProperty('--progress',String(t/duration));
        frame=requestAnimationFrame(tick);
      }
      for(const source of playing.sources){
        source.node.start(when,offset);
        source.started=true;
      }
      button.removeAttribute('aria-busy');
      button.setAttribute('aria-pressed','true');
      button.querySelector('use').setAttribute('href','#pauseIcon');
      button.querySelector('span').textContent='일시 정지';
      tick();
    }catch(e){if(request===ticket){stop();note(errorText(e),true);}}
  }
  const lengthOf=r=>Number(r.clip.duration.toFixed(1))+'초';
  function refresh(){
    const row=currentRow(),both=!!(voice.buffer&&typing.buffer);
    const mismatch=both&&voice.clip.deviceId!==typing.clip.deviceId;
    const review=index===2&&!comparing,recording=!!recorder.row,choosing=index===-1;
    const prompt=!!row&&(!row.clip||recording||row===retaking);
    for(const section of [micSetup,$('inputActions'),$('inputCheck')])section.hidden=!choosing;
    if(choosing)inputStep.setAttribute('aria-current','step');else inputStep.removeAttribute('aria-current');
    form.dataset.view=choosing?'input':review?'review':prompt?'prompt':'take';
    form.classList.toggle('recording',recording);
    const picker=$('devicePicker');
    picker.hidden=!row||comparing;
    picker.querySelector('span').textContent=mic.device?.name||'마이크 선택';
    sampleDevice.disabled=recording||!sampleDevice.options.length;
    $('modelCancel').hidden=recording||form.hidden;
    $('modelSteps').inert=recording;
    $('modelSubmit').hidden=prompt;
    next.hidden=review||prompt||comparing;
    match.hidden=!review||!mismatch;
    tryModel.hidden=train.hidden=!review||mismatch;
    returnToReview.hidden=!comparing||prompt;
    $('modelSamples').hidden=review||choosing;
    $('modelReview').hidden=!review;
    steps.forEach((step,i)=>{
      if(i===index)step.setAttribute('aria-current','step');else step.removeAttribute('aria-current');
      step.disabled=recording||[!mic.ready()&&!voice.buffer,!voice.buffer,!both][i];
    });
    next.disabled=choosing?!mic.ready():review||recording||!row?.buffer;
    tryModel.disabled=!review||!both||mismatch;
    train.disabled=tryModel.disabled||!name.value.trim();
    let message='';
    if(review){
      if(mismatch)message='목소리와 키보드 소리를 다른 마이크로 녹음했어요.';
      else if(!name.value.trim())message='모델 이름을 입력해 주세요.';
    }else if(row?.clip&&row.clip.totalDuration>row.clip.duration)
      message='소리가 가장 많이 담긴 15초 구간을 골랐어요.';
    $('modelHint').textContent=message;
    for(const r of rows){
      r.element.hidden=r!==row;
      const hasClip=!!r.clip&&r!==retaking;
      const live=recorder.row===r;
      r.element.classList.toggle('capturing',live);
      r.element.classList.toggle('empty',!hasClip);
      // Keep the retake action beside Next and identify the captured
      // device separately only if the next take would use a different one.
      const actions=r.element.querySelector('.sampleSource .modelButtons');
      const retake=row===r&&hasClip&&!live;
      r.element.classList.toggle('differentDevice',!!retake&&r.clip.deviceId!==mic.device?.id);
      actions.hidden=live||!!retake;
      if(retake){
        if(r.record.parentElement!==next.parentElement)next.before(r.record);
      }else if(r.record.parentElement!==actions)actions.append(r.record);
      r.header.textContent=live||!hasClip?r.instruction:r===mixed?
        (r.pending?'비교할 소리를 준비하고 있어요…':'목소리를 비교해 보세요'):r.label+' 녹음을 들어보세요';
      r.record.querySelector('span').textContent=hasClip?'다시 녹음':'녹음 시작';
      r.record.disabled=!mic.ready();
      r.record.classList.toggle('primary',!hasClip);
      r.record.classList.toggle('secondary',hasClip);
      r.play.disabled=!hasClip||r.pending;
      if(r.reviewPlay)r.reviewPlay.disabled=!r.buffer;
      r.controls.hidden=!hasClip||live;
      if(r===mixed){
        r.device.textContent=mic.device?.name||'';
        r.device.hidden=live||hasClip;
        r.modes.hidden=!r.buffer;
      }
      if(playing?.button!==r.play){
        r.play.querySelector('span').textContent=r.pending?'준비 중…':r.buffer||!r.clip?'들어보기':'다시 시도';
        r.play.setAttribute('aria-busy',String(r.pending));
      }
      if(review&&r.review){
        r.review.querySelector('strong').textContent=r.label+' · '+lengthOf(r);
        const desc=r.review.querySelector('p');
        desc.title=desc.textContent=r.clip.tracks[0].title;
      }
    }
  }
  function lock(value){
    busy=value;
    $('modelFields').disabled=value;
    $('modelCancel').disabled=value;
    $('personalCreate').disabled=toggle.disabled=$('personalRemove').disabled=$('personalReplace').disabled=value;
    $('personalSettings').setAttribute('aria-busy',String(value));
  }
  function clearClip(row){
    row.version++;
    row.buffer=null;row.pending=false;
    if(row===mixed){row.versions=null;row.modes.querySelector('input').checked=true;}
    row.region.buffer(null);
    sampleError(row);
  }
  async function decode(wav){
    context ||= new AudioContext();
    return context.decodeAudioData(wav instanceof ArrayBuffer?wav:new Uint8Array(wav).buffer);
  }
  async function prepare(row){
    stop();note();clearClip(row);
    const version=row.version;
    row.pending=true;
    refresh();
    try{
      const wav=await invoke('listen',{kind:row.kind});
      if(version!==row.version)return;
      const data=await decode(wav);
      if(version!==row.version)return;
      if(row===mixed){
        const versions={original:data};
        // Build both alternatives once, before playback. Switching keeps the
        // same playhead and never changes the saved model.
        for(const mode of ['default','personal']){
          const raw=await invoke('preview',{mode,taps:$('modelTaps').checked});
          if(version!==row.version)return;
          versions[mode]=await decode(raw);
          if(version!==row.version)return;
        }
        row.versions=versions;
      }
      row.buffer=data;
      row.region.buffer(data);
    }catch(e){if(version===row.version)sampleError(row,errorText(e));}
    finally{if(version===row.version){row.pending=false;refresh();}}
  }
  function setClip(row,clip){
    retaking=null;
    if(row!==mixed){
      // A mixed preview belongs to exactly one accepted pair of takes.
      clearClip(mixed);
      mixed.clip=null;
      mixed.title.textContent=mixed.title.title='';
    }
    row.clip=clip;
    row.title.title=row.title.textContent=clip.tracks[0].title+' · '+lengthOf(row);
    prepare(row);
  }
  function addRow(kind,label,desc){
    const element=$('sampleTemplate').content.firstElementChild.cloneNode(true);
    const review=kind==='mixed'?null:$('reviewSampleTemplate').content.firstElementChild.cloneNode(true);
    const find=s=>element.querySelector(s);
    const row={i:rows.length,kind,label,element,review,title:find('.sampleFilename'),
      record:find('.sampleRecord'),live:find('.recordLive'),clock:find('.recordTime'),state:find('.recordState'),header:find('h2'),
      instruction:kind==='voice'?'키보드는 치지 말고 편하게 읽어 주세요':kind==='mixed'?'말하면서 키보드를 쳐 주세요':'말없이 키보드를 쳐 주세요',
      play:find('.samplePlay'),finish:find('.recordFinish'),controls:find('.sampleControls'),
      error:find('.sampleError'),reviewPlay:review?.querySelector('.samplePlay'),version:0};
    element.dataset.kind=kind;
    row.region=createSampleRegion(element,label);
    row.header.textContent=row.instruction;
    if(kind==='voice')row.guide=createReadingGuide(find('.sampleDesc'));
    else find('.sampleDesc').textContent=desc;
    for(const button of [row.play,row.reviewPlay].filter(Boolean)){
      button.setAttribute('aria-label',label+' 재생 또는 일시 정지');
      button.onclick=()=>listen(row,button);
    }
    row.record.onclick=()=>{
      if(busy||recorder.row||form.hidden||currentRow()!==row||!mic.ready())return;
      stop();note();sampleError(row);
      recorder.start(row,mic.device.id);
    };
    find('.recordCancel').onclick=()=>{
      recorder.cancel();
      focusAfterNavigation(row.record);
    };
    row.finish.onclick=recorder.finish;
    const seek=row.region.seek;
    let resume=false;
    seek.oninput=()=>{
      resume=resume||playing?.row===row;
      stop();row.region.progress(+seek.value);
    };
    seek.onchange=()=>{
      if(resume&&+seek.value<row.buffer?.duration)listen(row,row.play);
      resume=false;
    };
    if(review){
      const edit=review.querySelector('.editSample');
      edit.setAttribute('aria-label',label+' 녹음 수정');
      edit.onclick=()=>move(row.i);
      $('modelReviewRows').append(review);
    }else{
      row.device=document.createElement('p');
      row.device.className='trialDevice';
      find('.sampleInfo').append(row.device);
      row.modes=$('modelModeTemplate').content.firstElementChild.cloneNode(true);
      row.controls.prepend(row.modes);
      row.modes.onchange=event=>{
        const data=row.versions?.[event.target.value];
        if(!data||currentRow()!==row)return;
        const at=+seek.value;
        row.buffer=data;
        row.region.buffer(data);
        row.region.progress(at);
        if(playing?.row!==row)return;
        const now=context.currentTime;
        for(const {node,gain} of playing.sources){
          const param=gain.gain;
          param.cancelScheduledValues(now);
          param.setValueAtTime(param.value,now);
          param.linearRampToValueAtTime(node.buffer===data?1:0,now+.008);
        }
      };
    }
    $('modelSamples').append(element);
    rows.push(row);
    return row;
  }
  const voice=addRow('voice','목소리');
  const typing=addRow('typing','키보드 소리','입력창은 필요 없어요.\n비밀번호나 개인정보는 입력하지 마세요.');
  const mixed=addRow('mixed','비교용 녹음','지금 녹음한 소리로만 비교해요.\n비밀번호나 개인정보는 입력하지 마세요.');
  function setStatus(data){
    status=data;
    $('personalName').textContent=data.exists?visibleName(data.name):'내 목소리와 키보드에 맞추기';
    $('personalCreate').hidden=data.exists;
    $('personalManage').hidden=$('personalSwitch').hidden=!data.exists;
    toggle.checked=data.enabled;
    summary.textContent=!data.exists?'방송용 마이크로 목소리와 키보드 소리를 따로 녹음해요.':data.enabled?'개인 모델을 사용하고 있어요.':'기본 모델을 사용하고 있어요.';
    $('editorModel').hidden=!data.enabled;
    $('editorModel').title=$('editorModel').textContent=data.enabled?'개인 모델 · '+visibleName(data.name):'';
  }
  async function load(){
    lock(true);
    try{setStatus(await invoke('status'));}
    catch(e){
      setStatus({exists:true,enabled:false,name:'기존 개인 모델',unreadable:true});
      $('personalSwitch').hidden=true;
      summary.textContent=errorText(e);
    }
    finally{lock(false);}
  }
  function move(i,{compare=false,retake=null}={}){
    if(busy||i>=0&&steps[i].disabled&&i>index)return;
    mic.hide();
    recorder.cancel();stop();note();
    if(index!==i||comparing!==compare)for(const r of rows)r.region.progress(0);
    index=i;comparing=compare;retaking=retake;
    if(i===-1)mic.load();else refresh();
    back.title=(i>=0?'이전 단계로':fromWelcome?'시작 화면으로':'설정으로')+' 돌아가기 (Esc)';
    back.setAttribute('aria-label',back.title.split(' (')[0]);
    $('setupPanel').scrollTop=0;
    (i===-1?micSetup:currentRow()?.element||$('modelReview')).querySelector('h2').focus({preventScroll:true});
  }
  function clearSession(){
    recorder.cancel();
    mic.reset();channel.clear();
  }
  function close(){
    clearSession();stop();
    for(const r of rows){
      clearClip(r);
      r.clip=null;
      r.title.textContent=r.title.title='';
      if(r.review)r.review.querySelector('p').title=r.review.querySelector('p').textContent='';
    }
    mixed.device.textContent='';comparing=false;retaking=null;
    name.value='';prefs.hidden=false;form.hidden=true;
    $('modelCancel').hidden=true;
    $('recordHelp').hidden=true;
    back.title='편집기로 돌아가기 (Esc)';
    back.setAttribute('aria-label','편집기로 돌아가기');
    $('setupPanel').scrollTop=scroll;
    focusAfterNavigation(status.exists?$('personalReplace'):$('personalCreate'));
  }
  function cancelWizard(){
    if(busy||form.hidden)return;
    close();
    onCancel?.();
  }
  function start(options){
    fromWelcome=options?.fromWelcome===true;
    note();
    scroll=$('setupPanel').scrollTop;
    $('modelTaps').checked=false;
    name.value=status.exists&&!status.unreadable?status.name:'내 마이크';
    prefs.hidden=true;form.hidden=false;
    $('recordHelp').hidden=false;
    move(-1);
  }
  async function change(action,args){
    if(busy)return;
    stop();note();lock(true);
    if(action==='train'){train.textContent='학습 중…';train.setAttribute('aria-busy','true');}
    try{
      setStatus(await invoke(action,args));
      if(!form.hidden)close();
      onChange();
      note(action==='delete'?'개인 모델을 삭제했어요. OBS를 다시 시작하면 기본 모델로 돌아가요.':
        action==='train'?'편집기에 적용했어요. OBS는 방송이나 녹화를 마친 뒤 다시 시작해 주세요.':'');
    }catch(e){toggle.checked=status.enabled;note(errorText(e),true);}
    finally{
      lock(false);
      train.textContent='만들고 적용';train.removeAttribute('aria-busy');
      if(!form.hidden&&!$('modelError').hidden)$('modelError').scrollIntoView({block:'nearest'});
      if(form.hidden&&action!=='enable'){
        focusAfterNavigation(status.exists?$('personalReplace'):$('personalCreate'));
        $('personalSettings').scrollIntoView({block:'nearest'});
      }
    }
  }
  function ask(remove){
    stop();
    $('modelConfirmTitle').textContent=remove?'개인 모델을 삭제할까요?':'기존 모델을 바꿀까요?';
    $('modelConfirmHint').textContent='‘'+visibleName(status.name)+'’ 모델이 '+(remove?'삭제되고 기본 모델로 돌아가요.':'새 모델로 바뀌어요. 이전 모델은 복구할 수 없어요.');
    $('modelProceed').textContent=remove?'삭제':'바꾸고 적용';
    $('modelProceed').onclick=()=>dismissDialog(confirm,()=>{if(remove)change('delete');else submit();});
    presentDialog(confirm);
  }
  function submit(){
    if(!train.disabled)change('train',{name:name.value.trim(),taps:$('modelTaps').checked});
  }
  // Never start recording on navigation. Let the user confirm the device.
  match.onclick=()=>{
    if(mic.select(voice.clip.deviceId))move(1,{retake:typing});
    else if(mic.select(typing.clip.deviceId))move(0,{retake:voice});
    else move(-1);
  };
  tryModel.onclick=()=>{
    if(!mic.select(voice.clip.deviceId)){move(-1);return;}
    move(2,{compare:true});
  };
  returnToReview.onclick=()=>move(2);
  inputStep.onclick=()=>move(-1);
  steps.forEach((button,i)=>button.onclick=()=>move(i));
  next.onclick=()=>move(index+1);
  $('modelKeep').onclick=()=>dismissDialog(confirm);
  $('personalCreate').onclick=$('personalReplace').onclick=start;
  $('personalRemove').onclick=()=>ask(true);
  $('modelCancel').onclick=cancelWizard;
  name.oninput=()=>{note();refresh();};
  form.addEventListener('keydown',event=>{
    if(event.defaultPrevented||event.isComposing||event.altKey||event.ctrlKey||event.metaKey||busy)return;
    if(recorder.row){
      if(event.code==='Backspace'||(event.code==='Space'&&event.target===recorder.row.live))event.preventDefault();
      return;
    }
    if(event.code==='Space'&&currentRow()?.buffer&&!currentRow().controls.hidden&&!event.target.closest('button,select,input,summary')){
      event.preventDefault();
      if(!event.repeat)currentRow().play.click();
    }
  });
  toggle.onchange=()=>change('enable',{enabled:toggle.checked});
  $('modelTaps').onchange=()=>{if(mixed.clip)prepare(mixed);};
  train.onclick=()=>status.exists?ask(false):submit();
  $('help').addEventListener('click',()=>{
    stop();mic.stop();if(!busy)recorder.cancel();
    $('guide').scrollTop=0;
  });
  window.addEventListener('pagehide',()=>{if(!form.hidden)clearSession();stop();context?.close().catch(()=>{});});
  document.addEventListener('visibilitychange',()=>{if(document.hidden){stop();mic.stop();if(!busy)recorder.cancel();}});
  const ready=load();
  return {async start(options){
    await ready;
    if(!busy&&!$('setupPanel').hidden&&form.hidden)start(options);
  },back(){
    if(busy&&status)return true;
    if(form.hidden)return false;
    if(recorder.row)recorder.cancel();
    else if(comparing)move(2);else if(index>=0)move(index-1);else cancelWizard();
    return true;
  }};
}
