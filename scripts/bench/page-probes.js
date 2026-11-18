// page-probes.js: in-page instrumentation, injected at document start into the top frame
// by both web drivers (Chrome: Page.addScriptToEvaluateOnNewDocument; WebKit: WKUserScript),
// so both browsers are timed by the same code. It only observes: no clicks, no settings.
//
// window.__ytb collects, in milliseconds since the document's navigation start:
//   fcp, lcp             paint timing (PerformanceObserver), where the engine supports it
//   thumbs               when the first video thumbnail in the viewport had loaded and was
//                        painted, and when every one in the viewport had
//   video.sources        the first frame the watch page's player presented
//                        (requestVideoFrameCallback) for each thing it played: ads first,
//                        if any, then the video; video.done once the video itself plays
// Each probe switches itself off as soon as it has its answer (and the thumbnail one after
// 30 s at the latest), so nothing of this runs during the idle and playback measurements.
// Not run on its own.
(() => {
  if (window.top !== window || window.__ytb) return;
  const B = (window.__ytb = {
    fcp: null,
    lcp: null,
    thumbs: { first: null, viewport: null, inView: 0, done: 0 },
    video: { sources: [], done: false, epoch: 0 },
    click: null,
  });
  try {
    performance.setResourceTimingBufferSize(4000);
  } catch {}
  try {
    new PerformanceObserver((l) => {
      for (const e of l.getEntries()) if (e.name === 'first-contentful-paint') B.fcp = e.startTime;
    }).observe({ type: 'paint', buffered: true });
  } catch {}
  try {
    new PerformanceObserver((l) => {
      for (const e of l.getEntries()) {
        B.lcp = { t: e.startTime, size: e.size, tag: e.element ? e.element.tagName : null, url: (e.url || '').slice(0, 120) };
      }
    }).observe({ type: 'largest-contentful-paint', buffered: true });
  } catch {}

  // Video thumbnails (i.ytimg.com/vi/<id>/...) inside the viewport.
  const isThumb = (img) => /ytimg\.com\/(vi|vi_webp|an_webp)\//.test(img.currentSrc || img.src || '');
  function thumbState() {
    let inView = 0;
    let done = 0;
    for (const img of document.images) {
      if (!isThumb(img)) continue;
      const r = img.getBoundingClientRect();
      if (r.width < 60 || r.bottom <= 0 || r.top >= innerHeight || r.right <= 0 || r.left >= innerWidth) continue;
      inView++;
      if (img.complete && img.naturalWidth > 0) done++;
    }
    return { inView, done };
  }
  let allDoneSince = null;
  function watchThumbs() {
    // Checked inside an animation frame: the timestamp is the frame that paints them.
    const s = thumbState();
    const t = performance.now();
    if (B.thumbs.first == null && s.done >= 1) B.thumbs.first = t;
    // "Viewport painted": every thumbnail in the viewport has loaded, and that stayed true
    // for 500 ms (results render in batches). The time kept is when it first became true.
    if (s.inView >= 1 && s.done === s.inView) {
      allDoneSince ??= t;
      if (t - allDoneSince >= 500) {
        B.thumbs.viewport = allDoneSince;
        B.thumbs.inView = s.inView;
        B.thumbs.done = s.done;
        return;
      }
    } else {
      allDoneSince = null;
      B.thumbs.inView = s.inView;
      B.thumbs.done = s.done;
    }
    if (t < 30000) requestAnimationFrame(watchThumbs);
  }
  requestAnimationFrame(watchThumbs);

  // First presented video frames of the watch page's player. The player reuses one <video>
  // element and gives it a new source for each ad and then for the video, so the first
  // frame of every source is kept; once the video itself has been playing for half a
  // second the probe stops (no per-frame work is left running), and the harness reads
  // which source came first (an ad or the video) and when the video's own first frame was.
  const playerState = () => {
    const mp = document.getElementById('movie_player');
    try {
      return mp && mp.getPlayerState ? mp.getPlayerState() : null;
    } catch {
      return null;
    }
  };
  function hook(v) {
    if (v.__ytbEpoch === B.video.epoch || !v.requestVideoFrameCallback) return;
    v.__ytbEpoch = B.video.epoch;
    const epoch = B.video.epoch;
    let contentSince = null;
    const cb = (t, meta) => {
      if (epoch !== B.video.epoch || B.video.done) return;
      const mp = document.getElementById('movie_player');
      if (mp && mp.contains(v) && location.pathname === '/watch') {
        const adClass = mp.classList.contains('ad-showing') || mp.classList.contains('ad-interrupting');
        const src = v.currentSrc || v.src || '';
        let rec = B.video.sources.find((x) => x.src === src);
        if (!rec) {
          rec = { src, t, display: meta.expectedDisplayTime, mediaTime: meta.mediaTime, width: meta.width, height: meta.height,
                  duration: v.duration, adClass, frames: 0, v: new URLSearchParams(location.search).get('v') };
          B.video.sources.push(rec);
          contentSince = null;
        }
        rec.frames++;
        rec.adClassEver = rec.adClassEver || adClass;
        if (!adClass && playerState() === 1) {
          contentSince ??= t;
          if (t - contentSince >= 500) {
            rec.content = true;
            B.video.done = true;
            stopProbe();
            return;
          }
        } else contentSince = null;
      }
      v.requestVideoFrameCallback(cb);
    };
    v.requestVideoFrameCallback(cb);
  }
  // The player's <video> element is found by watching the DOM, only while a first frame
  // is being waited for: on a watch page from the start, elsewhere from armClick().
  const scan = () => document.querySelectorAll('video').forEach(hook);
  let observer = null;
  function startProbe() {
    if (observer) return;
    observer = new MutationObserver(scan);
    observer.observe(document, { childList: true, subtree: true });
    scan();
  }
  function stopProbe() {
    if (observer) observer.disconnect();
    observer = null;
  }
  if (location.pathname === '/watch') startProbe();

  /** Forget the frames seen so far and time from now (before clicking a result). */
  B.armClick = () => {
    B.video = { sources: [], done: false, epoch: B.video.epoch + 1 };
    stopProbe();
    startProbe();
    B.click = performance.now();
    return B.click;
  };
  /** Stop the frame probe (before a measurement window). */
  B.stopVideoProbe = () => {
    B.video.done = true;
    stopProbe();
  };
})();
