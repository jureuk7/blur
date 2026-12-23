'use strict';

function createObsGuide(mac) {
  const get=id=>document.getElementById(id);
  const dialog=get('obsGuide'), demo=dialog.querySelector('.obsDemo');
  const play=get('guidePlay'), next=get('guideNext'), prev=get('guidePrev');
  const reduced=matchMedia('(prefers-reduced-motion: reduce)');
  const steps=[
    'OBS를 열고 오디오 믹서에서 방송에 쓰는 마이크를 '+(mac?'보조 클릭(두 손가락 클릭)':'마우스 오른쪽 버튼으로 클릭')+'한 뒤 ‘필터’를 선택하세요.',
    '왼쪽 아래 +를 눌러 ‘Keyveil · 타건음 변환’을 선택하세요. 이미 목록에 있다면 다시 추가할 필요 없어요.',
    '이름은 그대로 두고 ‘확인’을 누르세요. OBS가 영어로 설정돼 있다면 ‘Keyveil · Keyboard texture’로 표시돼요.',
    '필터 왼쪽의 눈 아이콘이 켜져 있는지 확인하세요. OBS 설정 → 오디오에서 샘플 레이트를 48 kHz로 맞춰야 마이크 소리가 나요.'
  ];
  let index=0, timer=0;
  demo.classList.toggle('mac',mac);
  function stop(){
    clearTimeout(timer);
    timer=0;
    demo.classList.add('paused');
    play.textContent=index===steps.length-1?'다시 보기':'재생';
  }
  function show(i,auto=false){
    index=i;
    stop();
    demo.dataset.step=String(i);
    get('guideCount').textContent=(i+1)+' / '+steps.length;
    get('guideText').textContent=steps[i];
    prev.disabled=i===0;
    next.textContent=i===steps.length-1?'완료':'다음';
    if(auto && i<steps.length-1){
      play.textContent='일시 정지';
      demo.classList.remove('paused');
      timer=setTimeout(()=>show(i+1,true),5200);
    }
  }
  play.onclick=()=>{
    if(timer)stop();
    else show(index===steps.length-1?0:index,true);
  };
  prev.onclick=()=>show(index-1);
  next.onclick=()=>index===steps.length-1?dismissDialog(dialog):show(index+1);
  get('guideClose').onclick=()=>dismissDialog(dialog);
  dialog.addEventListener('close',stop);
  window.addEventListener('blur',()=>{if(dialog.open)stop();});
  return ()=>{
    show(0,!reduced.matches);
    presentDialog(dialog);
  };
}
