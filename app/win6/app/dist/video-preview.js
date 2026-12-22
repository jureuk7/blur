'use strict';

// Each native response is a self-contained, locally processed MP4. Never
// expose the source path to the webview or play the original soundtrack.
function createVideoPreview(tauri){
  const el=id=>document.getElementById(id);
  const dialog=el('videoPreview'),player=el('videoPlayer'),name=el('videoName');
  const previous=el('videoPrevious'),next=el('videoNext'),range=el('videoRange');
  const loading=el('videoLoading'),error=el('videoError');
  const unplayable='영상을 재생할 수 없어요. 다시 시도해 주세요.';
  const span=10;
  let request,from,to,anchor,page,serial=0,url,timeout;

  // Share a boundary between adjacent pages. Avoid a separate, unusable
  // final page when an audio track runs a few milliseconds past the video.
  function boundary(index){
    const at=anchor+index*span;
    if(at<=from+1e-6)return from;
    if(at>=to-1e-6)return to;
    return Math.min(to-.1,Math.max(from+.1,at));
  }

  function release(){
    clearTimeout(timeout);
    player.onloadedmetadata=player.onerror=null;
    player.pause();
    player.hidden=true;
    if(url){
      player.removeAttribute('src');
      player.load();
      URL.revokeObjectURL(url);
      url=null;
    }
  }

  async function load(index){
    if(!dialog.open||dialog.inert)return;
    const token=++serial;
    const current=()=>token===serial&&dialog.open&&!dialog.inert;
    release();
    // An editor page can begin between regular 10s boundaries. Keep that
    // anchor so travelling back and forth never skips or repeats a slice.
    page=index;
    const start=boundary(index),end=boundary(index+1);
    range.textContent=mediaTime(start,3)+' – '+mediaTime(end,3);
    error.hidden=true;
    loading.hidden=false;
    previous.disabled=next.disabled=true;
    function ready(){
      loading.hidden=true;
      previous.disabled=start<=from+1e-6;
      next.disabled=end>=to-1e-6;
    }
    function fail(text){
      if(!current())return;
      release();
      ready();
      el('videoErrorText').textContent=text;
      error.hidden=false;
    }
    try{
      const {mic,extras,texture}=request;
      const data=await tauri.core.invoke('video_preview',{
        mic,extras,texture,start,seconds:Math.min(span,end-start)
      });
      if(!current())return;
      const bytes=Array.isArray(data)?Uint8Array.from(data):data;
      if(!bytes?.byteLength)throw Error(unplayable);
      url=URL.createObjectURL(new Blob([bytes],{type:'video/mp4'}));
      player.onerror=()=>{if(player.error)fail(unplayable);};
      player.onloadedmetadata=()=>{
        if(!current()||player.currentSrc!==url)return;
        clearTimeout(timeout);
        if(!player.videoWidth){fail(unplayable);return;}
        ready();
        player.hidden=false;
      };
      timeout=setTimeout(()=>fail(unplayable),10000);
      player.src=url;
    }catch(e){
      fail(String(e?.message||e||unplayable));
    }
  }
  function open(params){
    if(dialog.open)return;
    request=params;
    const selection=params.selection;
    from=selection?.from??0;
    to=Math.min(params.duration,selection?.to??params.duration);
    anchor=to-from>span&&selection?.page>=from&&selection.page<to?selection.page:from;
    previous.hidden=next.hidden=to-from<=span;
    name.title=name.textContent=params.name;
    presentDialog(dialog);
    load(0);
  }
  function stop(){
    ++serial;
    player.pause();
  }
  function cleanup(){
    ++serial;
    release();
    request=null;
  }
  previous.onclick=()=>load(page-1);
  next.onclick=()=>load(page+1);
  el('videoRetry').onclick=()=>load(page);
  el('videoClose').onclick=()=>{stop();dismissDialog(dialog);};
  dialog.addEventListener('cancel',stop);
  dialog.addEventListener('close',()=>{if(!dialog.open)cleanup();});
  window.addEventListener('pagehide',cleanup);
  return {open};
}
