'use strict';

// A track name can hint at the mic. Only a user action commits the choice.
function micByName(tracks){
  const matches=tracks.filter(({title})=>{
    const name=String(title||'').normalize('NFKC').trim();
    return /^(?:(?:usb|obs|내장|외장)\s+)?(?:mic(?:rophone)?(?:\s*\/\s*aux)?|마이크(?:\s*\/\s*보조)?)(?:\s*[-#]?\s*\d+)?$/i.test(name);
  });
  return matches.length===1 ? matches[0].index : null;
}

function createMicList({tauri,preview,trackOption}){
  const el=id=>document.getElementById(id);
  const dialog=el('micListDialog'), list=el('micListRows'), status=el('micListStatus');
  const mic=el('mic'), pick=el('micListOpen'), listen=el('micListen'), apply=el('micListApply');
  const timeline=el('micListTimeline');
  const message=text=>{status.textContent=text;status.hidden=!text;};
  const audition=createAudition((cmd,args)=>tauri.core.invoke(cmd,args),message,timeline,'micList');
  let source=null, hint=null;

  function refresh(file,busy){
    if(file!==source){
      source=file;
      hint=source ? micByName(source.tracks) : null;
      el('micListHint').textContent=hint===null ? '게임 소리나 음악이 섞이지 않은 트랙이 좋아요.'
        : '트랙 '+(hint+1)+'에 마이크 소리가 있는지 들어보세요.';
    }
    const multi=source?.tracks.length>1;
    pick.disabled=listen.disabled=busy || !multi;
    listen.hidden=!multi || mic.value==='';
  }

  function row(track){
    const index=track.index;
    const item=document.createElement('div');
    item.className='reviewItem';
    // Only fixed markup goes through innerHTML. A file's title is plain text.
    item.innerHTML='<label><input type="radio" name="micListTrack"><span><strong></strong></span></label>'+
      '<span class="auditionTime" hidden></span>'+
      '<button type="button" class="reviewPlay" aria-pressed="false"><svg aria-hidden="true"><use href="#playIcon"/></svg></button>';
    const input=item.querySelector('input');
    input.value=String(index);
    input.checked=mic.value===input.value;
    const title=item.querySelector('strong');
    title.textContent=title.title=trackOption(track).text;
    if(index===hint){
      const description=document.createElement('span');
      description.textContent='트랙 이름으로 추천했어요.';
      title.after(description);
    }
    const clock=item.querySelector('.auditionTime');
    const button=item.querySelector('button');
    button.title='트랙 '+(index+1)+' 원본 듣기';
    button.setAttribute('aria-label',button.title);
    button.onclick=()=>audition.play({button,index,clock,at:0});
    return item;
  }

  function open(){
    if(pick.disabled || document.querySelector('dialog[open]'))return;
    preview.pause();
    message('');
    audition.reset(source.duration,preview.selection());
    timeline.hidden=false;
    list.replaceChildren(...source.tracks.map(row));
    const current=list.querySelector('input:checked');
    apply.disabled=!current;
    presentDialog(dialog);
    list.scrollTop=0;
    current?.scrollIntoView({block:'nearest'});
  }
  function close(done){
    audition.close();
    dismissDialog(dialog,done);
  }
  list.onchange=()=>{apply.disabled=!list.querySelector('input:checked');};
  apply.onclick=()=>{
    const chosen=list.querySelector('input:checked');
    if(!chosen)return;
    const range=audition.selection();
    close(()=>{
      if(mic.value!==chosen.value){
        mic.value=chosen.value;
        mic.dispatchEvent(new Event('change',{bubbles:true}));
      }
      preview.restore(range);
      focusAfterNavigation(listen);
    });
  };
  pick.onclick=listen.onclick=open;
  el('micListClose').onclick=()=>close();
  dialog.oncancel=audition.close;
  dialog.onclose=()=>{if(!dialog.open)audition.close();};
  return {refresh};
}
