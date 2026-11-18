// avplayer.mjs: yt-lite's playback pipeline outside the app: the Rust resolver example and
// the AVPlayer helper (avplayer-ttff.swift). app-ttff.mjs times the two stages with it;
// app.mjs uses describe() to record what AVPlayer decodes for each video the app played
// (codec, frame size, frame rate, variant bitrate), which cannot be read out of the app.
// Not run on its own. Needs $BENCH_SCRATCH/bin/resolve and bin/avplayer-ttff (build.sh).

import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import fs from 'node:fs';
import path from 'node:path';
import { SCRATCH, now } from './common.mjs';

const execFileP = promisify(execFile);
export const RESOLVE = path.join(SCRATCH, 'bin/resolve');
export const AVPLAYER = path.join(SCRATCH, 'bin/avplayer-ttff');

/** "98.478666ms", "1.204s", "950µs" (Rust's Duration debug format) -> milliseconds. */
function rustDurationMs(text) {
  const m = text.match(/^([\d.]+)(ns|µs|us|ms|s)$/);
  if (!m) return null;
  return Number(m[1]) * { ns: 1e-6, 'µs': 1e-3, us: 1e-3, ms: 1, s: 1000 }[m[2]];
}

/** Runs the resolver example: the time it prints for the resolve call, and the HLS URL. */
export async function resolve(id, maxHeight = 1080) {
  const t0 = now();
  const { stdout } = await execFileP(RESOLVE, [id, String(maxHeight)], { timeout: 60000, maxBuffer: 16 << 20 });
  const wall = now() - t0;
  const took = (stdout.match(/resolved in (\S+)/) || [])[1];
  const hls = (stdout.match(/^hls: (\S+)/m) || [])[1];
  const video = stdout.match(/^video: itag (\d+) (\S+) (\S+) Some\((\d+)\)p (?:Some\((\d+)\)|None)fps (\d+) kbps/m);
  if (!hls) throw new Error(`the resolver returned no HLS playlist:\n${stdout.replace(/https:\S+/g, '<url>').slice(0, 400)}`);
  return {
    resolve_ms: took ? rustDurationMs(took) : null,
    process_wall_ms: wall,
    hls,
    // The best DASH video stream the resolver lists (the app plays the HLS playlist instead).
    dash_video: video ? { itag: Number(video[1]), codec: video[3], height: Number(video[4]), fps: Number(video[5] || 0), kbps: Number(video[6]) } : null,
  };
}

/** Opens the HLS URL in AVPlayer set up like the app's; see avplayer-ttff.swift. */
export async function avplayer(hls, maxHeight = 1080, playSeconds = 0) {
  const { stdout } = await execFileP(
    AVPLAYER,
    [hls, '--max-height', String(maxHeight), '--play-seconds', String(playSeconds), '--timeout', '60'],
    { timeout: (90 + playSeconds) * 1000, maxBuffer: 16 << 20 },
  ).catch((e) => ({ stdout: e.stdout || '' }));
  const line = stdout.trim().split('\n').pop();
  try {
    return JSON.parse(line);
  } catch {
    throw new Error('avplayer-ttff produced no result');
  }
}

/** The variants the HLS master playlist offers (bitrate, resolution, codecs). */
async function variants(hls) {
  try {
    const text = await (await fetch(hls)).text();
    const out = [];
    for (const line of text.split('\n')) {
      if (!line.startsWith('#EXT-X-STREAM-INF:')) continue;
      const attr = (k) => (line.match(new RegExp(`${k}=("([^"]*)"|[^,]*)`)) || [])[1]?.replace(/"/g, '');
      out.push({ bandwidth_kbps: Math.round(Number(attr('BANDWIDTH')) / 1000), resolution: attr('RESOLUTION'), codecs: attr('CODECS'), fps: Number(attr('FRAME-RATE')) || null });
    }
    return out.sort((a, b) => a.bandwidth_kbps - b.bandwidth_kbps);
  } catch {
    return null;
  }
}

/**
 * What AVPlayer plays for this video: the same player settings and stream as the app,
 * played outside it for 30 s (volume 0), read from the player's access log. Kept per
 * video id in $BENCH_SCRATCH for the rest of the pass, so each video is played once.
 */
export async function describe(id, maxHeight = 1080) {
  const cache = path.join(SCRATCH, `avplayer-describe-${id}.json`);
  try {
    return JSON.parse(fs.readFileSync(cache, 'utf8'));
  } catch {}
  let d;
  try {
    const r = await resolve(id, maxHeight);
    const p = await avplayer(r.hls, maxHeight, 30);
    const last = (p.access_log || []).at(-1) || {};
    const [w, h] = (p.presentation_size || '0x0').split('x').map(Number);
    d = {
      note: 'Same AVPlayer settings and stream as the app, played outside it for 30 s.',
      video_id: id,
      codec: p.video_codec ?? null,
      width: w,
      height: h,
      fps: p.frame_rate ? Number(p.frame_rate.toFixed(2)) : null,
      variant_bitrate_kbps: last.indicated_bitrate ? Math.round(last.indicated_bitrate / 1000) : null,
      dropped_video_frames: (p.access_log || []).reduce((s, e) => s + Math.max(0, e.dropped_video_frames || 0), 0),
      stalls: (p.access_log || []).reduce((s, e) => s + Math.max(0, e.stalls || 0), 0),
      variant_switches: Math.max(0, (p.access_log || []).length - 1),
      first_frame_size: p.first_frame_size ?? null,
      resolver_best_dash_video: r.dash_video,
      hls_variants: await variants(r.hls),
      error: p.error,
    };
  } catch (e) {
    return { video_id: id, error: e.message };
  }
  fs.writeFileSync(cache, JSON.stringify(d));
  return d;
}
