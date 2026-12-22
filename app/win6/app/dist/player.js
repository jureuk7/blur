'use strict';

// The editor and comparison view load at most ten seconds at a time. Decode
// ahead of the playhead, but only publish a page when its audio becomes current.
function createChunkPlayer({load, onPage, onPosition, onState, onError}) {
  const rate = 48000, halfFrame = .5 / rate;
  let context, session, channelIndex = 0;
  const state = () => onState({playing: !!session?.current, pending: !!session && !session.current});

  function elapsed(page) {
    const t = Math.max(context.currentTime, page.when) - page.origin;
    return page.loop ? t % page.seconds : Math.min(t, page.seconds);
  }
  function release(page) {
    if (!page?.nodes) return;
    for (const {source, gain, started} of page.nodes) {
      source.onended = null;
      if (started && !page.ended) source.stop();
      source.disconnect();
      gain.disconnect();
    }
    page.nodes = [];
  }
  function pause() {
    const run = session;
    if (!run) return;
    session = null;
    clearTimeout(run.timer);
    cancelAnimationFrame(run.frame);
    // If the main thread was busy at a boundary the next audio can already
    // be audible before the previous source's ended event is delivered.
    let current = run.current;
    if (run.next?.nodes && context.currentTime >= run.next.when) {
      current = run.next;
      onPage(current.at, current.data);
    }
    if (current) onPosition(elapsed(current));
    release(run.current);
    release(run.next);
    state();
  }
  function channel(index) {
    channelIndex = index;
    for (const page of [session?.current, session?.next]) {
      if (!page?.nodes) continue;
      const now = context.currentTime;
      page.nodes.forEach(({gain}, i) => {
        const control = gain.gain;
        control.cancelScheduledValues(now);
        control.setValueAtTime(control.value, now);
        control.linearRampToValueAtTime(i === index ? 1 : 0, now + .008);
      });
    }
  }
  function schedule(run, page, data, deadline) {
    const frames = data.pcm[0].length;
    if (!frames || frames > 10 * rate || data.pcm.some(samples => samples.length !== frames))
      throw Error('소리를 불러오지 못했어요.');
    page.data = data;
    page.seconds = frames / rate;
    // A microphone stream can end before the video track in the same file.
    page.last = page.seconds < 10 || page.at + 10 >= run.to - halfFrame;
    page.loop = run.repeat && page.at === run.from && page.last;
    page.nodes = [];
    for (const [i, samples] of data.pcm.entries()) {
      const buffer = context.createBuffer(1, frames, rate);
      buffer.copyToChannel(samples, 0);
      const source = context.createBufferSource(), gain = context.createGain();
      source.buffer = buffer;
      source.loop = page.loop;
      gain.gain.value = i === channelIndex ? 1 : 0;
      source.connect(gain);
      gain.connect(context.destination);
      page.nodes.push({source, gain});
    }
    const offsetFrames = Math.round(page.offset * rate);
    const offset = offsetFrames < frames ? offsetFrames / rate : 0;
    page.when = deadline > context.currentTime ? deadline : context.currentTime + .012;
    page.origin = page.when - offset;
    page.nodes[0].source.onended = () => {
      page.ended = true;
      if (session === run && run.current === page) finish(run, page);
    };
    for (const node of page.nodes) {
      node.source.start(page.when, offset);
      node.started = true;
    }
  }
  function present(run) {
    const page = run.current = run.next;
    run.next = null;
    onPage(page.at, page.data);
    state();
    function tick() {
      if (session !== run || run.current !== page) return;
      onPosition(elapsed(page));
      run.frame = requestAnimationFrame(tick);
    }
    tick();
    if (page.loop) return;
    const next = !page.last ? page.at + 10 : run.repeat ? run.from : null;
    if (next !== null) {
      run.next = {at: next, offset: 0};
      queue(run, run.next, page.origin + page.seconds);
    }
    // A very short final page can end before the previous event is dispatched.
    if (page.ended) finish(run, page);
  }
  function finish(run, page) {
    cancelAnimationFrame(run.frame);
    release(page);
    run.current = null;
    if (run.next?.nodes) return present(run);
    onPosition(page.seconds);
    if (!run.next || run.next.failed) session = null;
    state();
    if (run.next?.failed) onError(run.next.error);
  }
  async function queue(run, page, deadline, ready) {
    const delay = seconds => new Promise(resolve => { run.timer = setTimeout(resolve, seconds * 1000); });
    try {
      const beforeDecode = deadline - context.currentTime - 3;
      if (beforeDecode > 0) await delay(beforeDecode);
      if (session !== run) return;
      // Keep the loop entry available even when the final page is very short.
      const cached = page.at === run.from && run.loopEntry;
      const [data] = await Promise.all([cached || load(page.at, run.to), ready]);
      if (session !== run) return;
      if (run.repeat && page.at === run.from) run.loopEntry = data;
      const beforeStart = deadline - context.currentTime - 1;
      if (beforeStart > 0) await delay(beforeStart);
      if (session !== run) return;
      schedule(run, page, data, deadline);
      if (!run.current) present(run);
    } catch (error) {
      if (session !== run) return;
      if (run.current && run.next === page) {
        // A prefetch failure must not cut off the current, valid page.
        release(page);
        page.nodes = null;
        page.failed = true;
        page.error = error;
      } else {
        pause();
        onError(error);
      }
    }
  }
  function play(pageStart, offset, from, to, repeat = false) {
    pause();
    if (!(to > from)) return;
    if (pageStart < from || pageStart + offset >= to - halfFrame) {
      pageStart = from;
      offset = 0;
    } else if (offset >= 10 - halfFrame) {
      pageStart += 10;
      offset = 0;
    }
    const run = session = {from, to, repeat, next: {at: pageStart, offset: Math.max(0, offset)}};
    state();
    try {
      // Resume in the user gesture, before the first asynchronous decoder call.
      context ||= new AudioContext();
      const ready = context.state === 'running' ? undefined : context.resume();
      return queue(run, run.next, 0, ready);
    } catch (error) {
      pause();
      onError(error);
    }
  }
  function close() {
    pause();
    context?.close().catch(() => {});
    context = null;
  }
  return {play, pause, channel, close,
    get active() { return !!session; },
    get playing() { return !!session?.current; }
  };
}
