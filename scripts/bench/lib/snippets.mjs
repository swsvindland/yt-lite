// snippets.mjs: JavaScript evaluated inside youtube.com pages by the web drivers. Each
// snippet is one expression that returns a JSON string, so Chrome (Runtime.evaluate) and
// WebKit (evaluateJavaScript) run exactly the same text. Not run on its own.

/** Navigation timing, paint timing and what page-probes.js collected. */
export const PAGE_STATE = `(() => {
  const n = performance.getEntriesByType('navigation')[0];
  const B = window.__ytb || {};
  return JSON.stringify({
    url: location.href,
    title: document.title,
    nav: n ? { fetchStart: n.fetchStart, responseStart: n.responseStart, dcl: n.domContentLoadedEventEnd,
               load: n.loadEventEnd, redirects: n.redirectCount, type: n.type } : null,
    readyState: document.readyState,
    fcp: B.fcp ?? null, lcp: B.lcp ?? null, thumbs: B.thumbs ?? null, video: B.video ?? null, click: B.click ?? null,
    resources: performance.getEntriesByType('resource').length,
    now: performance.now(),
    visibility: document.visibilityState,
    viewport: [innerWidth, innerHeight],
    dpr: devicePixelRatio,
    userAgent: navigator.userAgent,
  });
})()`;

/**
 * The cookie-consent wall (consent.youtube.com, or the dialog over the page): clicks
 * "Reject all" and nothing else. Reports what it saw.
 */
export const CONSENT = `(() => {
  const text = (el) => ((el.getAttribute('aria-label') || '') + ' ' + (el.innerText || el.value || '')).replace(/\\s+/g, ' ').trim();
  const isReject = (s) => /(reject all|reject the use|avvis alle|alle ablehnen|tout refuser|rechazar todo)/i.test(s);
  const host = /^consent\\.(youtube|google)\\.com$/.test(location.hostname);
  const dialog = document.querySelector('ytd-consent-bump-v2-lightbox, #consent-bump, tp-yt-paper-dialog.ytd-consent-bump-v2-lightbox');
  const visible = dialog && dialog.getBoundingClientRect().height > 0;
  if (!host && !visible) return JSON.stringify({ wall: false });
  const scope = host ? document : dialog;
  const buttons = [...scope.querySelectorAll('button, input[type=submit], a[role=button]')];
  const b = buttons.find((x) => isReject(text(x)));
  if (!b) return JSON.stringify({ wall: true, clicked: false, where: host ? location.hostname : 'dialog', buttons: buttons.map(text).slice(0, 12) });
  b.click();
  return JSON.stringify({ wall: true, clicked: true, where: host ? location.hostname : 'dialog', label: text(b) });
})()`;

/** "Confirm you're not a bot" / CAPTCHA / unusual-traffic pages: the harness stops on these. */
export const BOT_WALL = `(() => {
  const body = (document.body && document.body.innerText || '').slice(0, 20000);
  const err = document.querySelector('#movie_player .ytp-error, ytd-enforcement-message-view-model, yt-playability-error-supported-renderers');
  const errText = err ? (err.innerText || '').replace(/\\s+/g, ' ').trim().slice(0, 300) : '';
  const sorry = /google\\.com\\/sorry|\\/sorry\\//.test(location.href);
  const bot = sorry || /confirm you.re not a bot|unusual traffic|not a robot/i.test(errText) ||
    (!!document.querySelector('iframe[src*="recaptcha"], #captcha-form, #recaptcha')) ||
    /our systems have detected unusual traffic/i.test(body);
  return JSON.stringify({ bot, sorry, error: errText || null });
})()`;

/** The watch page's player: what is playing, at what quality, and frame counters. */
export const PLAYER_INFO = `(() => {
  const p = document.getElementById('movie_player');
  const v = p && p.querySelector('video');
  if (!p || !v) return JSON.stringify({ player: false, url: location.href });
  const call = (f, ...a) => { try { return typeof p[f] === 'function' ? p[f](...a) : null; } catch (e) { return null; } };
  const q = v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : null;
  const r = v.getBoundingClientRect();
  const stats = call('getStatsForNerds') || {};
  const data = call('getVideoData') || {};
  const keep = {};
  for (const k of ['codecs', 'resolution', 'bandwidth_kbps', 'buffer_health_seconds', 'network_activity_bytes',
                   'dropped_frames', 'color', 'playback_categories', 'live_mode', 'debug_videoId', 'debug_playbackQuality', 'volume'])
    if (stats[k] != null) keep[k] = String(stats[k]).slice(0, 160);
  return JSON.stringify({
    player: true,
    ad: p.classList.contains('ad-showing') || p.classList.contains('ad-interrupting'),
    state: call('getPlayerState'),
    videoId: data.video_id || null,
    title: data.title || null,
    isLive: !!data.isLive,
    quality: call('getPlaybackQuality'),
    levels: call('getAvailableQualityLevels'),
    duration: call('getDuration'),
    currentTime: v.currentTime,
    paused: v.paused,
    muted: v.muted,
    volume: v.volume,
    readyState: v.readyState,
    videoWidth: v.videoWidth,
    videoHeight: v.videoHeight,
    elementCss: [Math.round(r.width), Math.round(r.height)],
    dpr: devicePixelRatio,
    frames: q ? { total: q.totalVideoFrames, dropped: q.droppedVideoFrames, corrupted: q.corruptedVideoFrames } : null,
    stats: keep,
    error: (p.querySelector('.ytp-error') || {}).innerText || null,
    visibility: document.visibilityState,
  });
})()`;

/** Where the ad's "Skip" button is (viewport coordinates of its centre), once it is offered. */
export const SKIP_BUTTON = `(() => {
  for (const b of document.querySelectorAll('#movie_player .ytp-skip-ad-button, #movie_player .ytp-ad-skip-button, #movie_player .ytp-ad-skip-button-modern, #movie_player button[class*="skip-ad"], #movie_player button[class*="ad-skip"]')) {
    const r = b.getBoundingClientRect();
    const st = getComputedStyle(b);
    if (r.width > 10 && r.height > 10 && st.visibility !== 'hidden' && st.display !== 'none' && Number(st.opacity) > 0.5 && !b.disabled)
      return JSON.stringify({ offered: true, x: r.left + r.width / 2, y: r.top + r.height / 2 });
  }
  return JSON.stringify({ offered: false });
})()`;

/** Asks the player for 1080p (it stays on "auto" otherwise, which follows the player's size). */
export const FORCE_1080 = `(() => {
  const p = document.getElementById('movie_player');
  if (!p || !p.setPlaybackQualityRange) return JSON.stringify({ ok: false });
  const levels = p.getAvailableQualityLevels ? p.getAvailableQualityLevels() : [];
  const want = levels.includes('hd1080') ? 'hd1080' : (levels.find((l) => /^(hd720|large|medium)$/.test(l)) || levels[0]);
  if (want) { p.setPlaybackQualityRange(want, want); }
  return JSON.stringify({ ok: !!want, asked: want || null, levels });
})()`;

/** Starts playback if the page did not autoplay (should not happen with autoplay allowed). */
export const ENSURE_PLAYING = `(() => {
  const p = document.getElementById('movie_player');
  const v = p && p.querySelector('video');
  if (!v) return JSON.stringify({ ok: false });
  const wasPaused = v.paused;
  if (v.paused && p.playVideo) p.playVideo();
  return JSON.stringify({ ok: true, wasPaused });
})()`;

/**
 * On a results page: arms the first-frame timer and clicks the result for `id` (or the
 * first video result if that id is not listed), like tapping a video in a list.
 * Returns { ok: false } while the page has no visible video result yet.
 */
export const clickResult = (id) => `(() => {
  const visible = (a) => { const r = a.getBoundingClientRect(); return r.height > 15 && r.width > 40 && r.bottom > 0 && r.top < innerHeight * 2; };
  const links = [...document.querySelectorAll('a[href*="/watch?v="]')].filter((a) => !a.closest('#masthead, ytd-mini-guide-renderer, tp-yt-app-drawer') && visible(a));
  if (!links.length) return JSON.stringify({ ok: false, reason: 'no video results found', anchors: document.querySelectorAll('a[href*="/watch?v="]').length });
  const want = ${JSON.stringify(id || '')};
  const mine = want ? links.filter((a) => (a.getAttribute('href') || '').includes('v=' + want)) : [];
  // the title link if there is one, else the thumbnail
  const a = mine.find((x) => x.id === 'video-title') || mine[0] || links.find((x) => x.id === 'video-title') || links[0];
  const href = a.getAttribute('href');
  const clicked = (href.match(/[?&]v=([\\w-]{11})/) || [])[1];
  const t = window.__ytb.armClick();
  a.click();
  return JSON.stringify({ ok: true, wanted: want || null, exact: mine.length > 0, clicked, href, t, results: links.length });
})()`;
