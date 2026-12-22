'use strict';

// Three short phrases with natural breathing room. Times refer to captured
// frames, not an animation timer or speech recognition. Never retain speech.
function createReadingGuide(host){
  const phrases=[
    [['안녕하세요,',.10,1.05],['다들',1.17,1.54],['잘',1.56,1.76],['들리시나요?',1.78,2.80]],
    [['오늘도',3.01,3.56],['와',3.61,3.80],['주셔서',3.83,4.37],['감사해요.',4.43,5.26]],
    [['채팅창',5.48,6.01],['잠깐',6.05,6.39],['보고',6.44,6.79],['시작할게요.',6.87,7.81]]
  ];
  host.classList.add('readingGuide');
  const lines=phrases.map(phrase=>{
    const line=document.createElement('span');
    line.className='readingLine';
    const words=phrase.map(([text,from,to],i)=>{
      const word=document.createElement('span');
      word.className='readingWord';
      word.textContent=text;
      const ink=document.createElement('span');
      ink.className='readingInk';
      ink.setAttribute('aria-hidden','true');
      ink.textContent=text;
      word.append(ink);
      if(i)line.append(' ');
      line.append(word);
      return {ink,from,to};
    });
    host.append(line);
    return {line,words,start:words[0].from};
  });
  function reset(){
    host.classList.remove('following','preroll');
    for(const {line,words} of lines){
      line.classList.remove('active','past');
      for(const {ink} of words)ink.style.removeProperty('--read');
    }
  }
  function update(seconds,counting){
    host.classList.toggle('preroll',counting);
    host.classList.toggle('following',seconds>0);
    lines.forEach(({line,words,start},i)=>{
      const past=seconds>=(lines[i+1]?.start??Infinity);
      const active=!past&&(i===0||seconds>=start);
      line.classList.toggle('past',past);
      line.classList.toggle('active',active);
      for(const {ink,from,to} of words){
        const read=Math.min(1,Math.max(0,(seconds-from)/(to-from)));
        const width=(read*100).toFixed(2)+'%';
        if(ink.style.getPropertyValue('--read')!==width)ink.style.setProperty('--read',width);
      }
    });
  }
  return {update,reset};
}
