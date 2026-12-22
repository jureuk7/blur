'use strict';

// Use the decoded recording for the waveform, the seek range and playback.
// For long takes this is the same contiguous excerpt the trainer receives.
function createSampleRegion(element,label){
  const stream=element.querySelector('.sampleStream');
  const seek=element.querySelector('.sampleSeek'),time=element.querySelector('.samplePosition');
  let duration=0;
  seek.setAttribute('aria-label',label+' 재생 위치');
  function waveform(values){
    if(!values?.length)return '';
    const count=Math.min(160,values.length);
    const peaks=new Float32Array(count);
    let max=0;
    for(let i=0;i<values.length;i++){
      const k=Math.floor(i*count/values.length),v=Math.abs(values[i]);
      if(v>peaks[k])peaks[k]=v;
      if(v>max)max=v;
    }
    let d='';
    for(let k=0;k<count;k++){
      const amplitude=max?Math.sqrt(peaks[k]/max)*36:0;
      d+='M'+((k+.5)*800/count).toFixed(2)+' '+(40-amplitude).toFixed(2)+'v'+Math.max(.2,2*amplitude).toFixed(2);
    }
    return d;
  }
  function progress(t){
    const at=Math.max(0,Math.min(t,duration));
    seek.value=at;
    seek.setAttribute('aria-valuetext',at.toFixed(1)+'초');
    stream.style.setProperty('--heard',(duration?100*at/duration:0)+'%');
    const fmt=s=>'0:'+s.toFixed(1).padStart(4,'0');
    time.textContent=duration?fmt(at)+' / '+fmt(duration):'';
  }
  function buffer(data){
    duration=data?.duration||0;
    const path=waveform(data?.getChannelData(0));
    for(const p of stream.querySelectorAll('path'))p.setAttribute('d',path);
    seek.max=String(duration);
    seek.disabled=!data;
    progress(0);
  }
  return {buffer,seek,progress};
}
