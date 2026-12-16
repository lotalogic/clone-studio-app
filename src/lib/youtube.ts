/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

/**
 * Video and audio links and time codes, without any DOM or network: the UI
 * and the mock use the same rules as the backend to accept or refuse a link
 * (`cs_engine::media::parse_media_link`). A YouTube link is read by its id
 * (the player can show it); any other public https link is handed to the
 * backend, whose yt-dlp says whether it holds a video or audio.
 */

export interface YouTubeLink {
  /** The 11-character video id. */
  videoId: string;
  /** From `t=` or `start=`, in seconds; null when the link has none. */
  startSecs: number | null;
  /** The link to hand to the backend and the browser, rebuilt from the id. */
  canonicalUrl: string;
}

export type YouTubeLinkError =
  | 'empty'
  /** Not https (http, javascript:, file:, ...). */
  | 'not-https'
  /** Not a URL at all, or a URL with credentials or an unusual port. */
  | 'malformed'
  | 'not-youtube'
  /** A YouTube page that is not a single video (channel, playlist, ...). */
  | 'no-video'
  | 'bad-id';

export type YouTubeLinkResult =
  | {ok: true; link: YouTubeLink}
  | {ok: false; error: YouTubeLinkError};

/** A link the backend may download from. */
export interface MediaLink {
  /** The YouTube id when it is a YouTube link (a player can show it). */
  videoId: string | null;
  /** From `t=` or `start=`, in seconds; null when the link has none. */
  startSecs: number | null;
  /** The link to hand to the backend: canonical for YouTube, else as given without its fragment. */
  canonicalUrl: string;
  /** What identifies the item before the backend knows it. */
  key: string;
}

export type MediaLinkError =
  | 'empty'
  | 'not-https'
  | 'malformed'
  /** This computer or the local network. */
  | 'local'
  /** A YouTube page that is not a single video (channel, playlist, ...). */
  | 'no-video'
  | 'bad-id';

export type MediaLinkResult = {ok: true; link: MediaLink} | {ok: false; error: MediaLinkError};

/** Names and literal addresses that never leave this machine or network. */
function isLocalHost(host: string): boolean {
  if (host === 'localhost' || !host.includes('.')) return true;
  if (/\.(local|localhost|internal|lan|home\.arpa)$/.test(host)) return true;
  if (host.startsWith('[')) return true;
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(host);
  if (!m) return false;
  const [a, b] = [Number(m[1]), Number(m[2])];
  return (
    a === 10 ||
    a === 127 ||
    a === 0 ||
    (a === 169 && b === 254) ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 100 && b >= 64 && b <= 127)
  );
}

/**
 * A YouTube link (by its id) or any other https link to a public host. A
 * link pasted without a scheme is read as https. The backend checks the
 * host's addresses again and asks yt-dlp what is there.
 */
export function parseMediaUrl(input: string): MediaLinkResult {
  const yt = parseYouTubeUrl(input);
  if (yt.ok) return {ok: true, link: {...yt.link, key: yt.link.videoId}};
  if (yt.error === 'empty' || yt.error === 'not-https' || yt.error === 'malformed') {
    return {ok: false, error: yt.error};
  }
  if (yt.error !== 'not-youtube') return {ok: false, error: yt.error};
  const raw = input.trim();
  const text = /^[a-z][a-z0-9+.-]*:\/\//i.test(raw) ? raw : `https://${raw}`;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return {ok: false, error: 'malformed'};
  }
  const host = url.hostname.toLowerCase().replace(/\.$/, '');
  if (isLocalHost(host)) return {ok: false, error: 'local'};
  // A public literal address names no site.
  if (/^[\d.]+$/.test(host)) return {ok: false, error: 'malformed'};
  url.hash = '';
  const start =
    parseYouTubeTime(url.searchParams.get('t')) ?? parseYouTubeTime(url.searchParams.get('start'));
  const canonicalUrl = url.toString();
  return {ok: true, link: {videoId: null, startSecs: start, canonicalUrl, key: canonicalUrl}};
}

const ID = /^[A-Za-z0-9_-]{11}$/;

const isYouTubeHost = (host: string) =>
  host === 'youtube.com' ||
  host.endsWith('.youtube.com') ||
  host === 'youtu.be' ||
  host === 'youtube-nocookie.com' ||
  host === 'www.youtube-nocookie.com';

/**
 * Seconds from a YouTube time parameter: `90`, `90s`, `1m30s`, `1h2m3s`.
 * null when it is not one.
 */
export function parseYouTubeTime(value: string | null): number | null {
  if (value === null) return null;
  const v = value.trim().toLowerCase();
  if (/^\d+(\.\d+)?s?$/.test(v)) return parseFloat(v);
  const m = /^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?$/.exec(v);
  if (!m || v === '') return null;
  return (Number(m[1] ?? 0) * 60 + Number(m[2] ?? 0)) * 60 + Number(m[3] ?? 0);
}

/**
 * Accepts a YouTube watch, share (youtu.be), shorts or embed link over https
 * and extracts the video id and the start time. A link pasted without a
 * scheme (`youtube.com/watch?v=…`) is read as https; any other scheme is
 * refused.
 */
export function parseYouTubeUrl(input: string): YouTubeLinkResult {
  const raw = input.trim();
  if (raw === '') return {ok: false, error: 'empty'};

  const hasScheme = /^[a-z][a-z0-9+.-]*:/i.test(raw);
  // "youtube.com:443/..." would look like a scheme; only a bare host is not.
  const text = hasScheme && !/^[\w.-]+:\d/.test(raw) ? raw : `https://${raw}`;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return {ok: false, error: 'malformed'};
  }
  if (url.protocol !== 'https:') return {ok: false, error: 'not-https'};
  // `https://youtube.com@evil.example/` has host evil.example, but refuse any
  // credentials anyway: no genuine YouTube link carries them.
  if (url.username !== '' || url.password !== '') return {ok: false, error: 'malformed'};
  if (url.port !== '') return {ok: false, error: 'malformed'};

  const host = url.hostname.toLowerCase().replace(/\.$/, '');
  if (!isYouTubeHost(host)) return {ok: false, error: 'not-youtube'};

  const segments = url.pathname.split('/').filter(Boolean);
  let id: string | null = null;
  if (host === 'youtu.be') {
    id = segments.length === 1 ? segments[0] : null;
  } else if (segments.length === 1 && segments[0] === 'watch') {
    id = url.searchParams.get('v');
  } else if (segments.length === 2 && (segments[0] === 'shorts' || segments[0] === 'embed')) {
    id = segments[1];
  } else {
    return {ok: false, error: 'no-video'};
  }
  if (id === null) return {ok: false, error: 'no-video'};
  if (!ID.test(id)) return {ok: false, error: 'bad-id'};

  // `t=` on watch and share links (also after `#`), `start=` on embeds.
  const hash = new URLSearchParams(url.hash.replace(/^#/, ''));
  const start =
    parseYouTubeTime(url.searchParams.get('t')) ??
    parseYouTubeTime(url.searchParams.get('start')) ??
    parseYouTubeTime(hash.get('t'));

  return {
    ok: true,
    link: {
      videoId: id,
      startSecs: start,
      canonicalUrl: `https://www.youtube.com/watch?v=${id}`,
    },
  };
}

/** Rounds to the tenth of a second the range controls work with. */
export const roundTenth = (secs: number) => Math.round(secs * 10) / 10;

/**
 * `m:ss.s` (or `h:mm:ss.s`), with the locale's decimal separator, for the
 * range fields: "1:05.3", "1:05,3".
 */
export function formatTimecode(secs: number, decimal = '.') {
  const tenths = Math.max(0, Math.round(secs * 10));
  const t = tenths % 10;
  const whole = Math.floor(tenths / 10);
  const s = whole % 60;
  const m = Math.floor(whole / 60) % 60;
  const h = Math.floor(whole / 3600);
  const ss = `${String(s).padStart(2, '0')}${decimal}${t}`;
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/**
 * Reads what someone typed in a range field: `65`, `65.3`, `1:05`, `1:05,3`,
 * `1:02:03.5`. Either `.` or `,` separates tenths. null when unreadable.
 */
export function parseTimecode(text: string): number | null {
  const v = text.trim().replace(',', '.');
  const m = /^(?:(?:(\d+):)?(\d{1,2}):)?(\d+(?:\.\d*)?)$/.exec(v);
  if (!m) return null;
  const hours = Number(m[1] ?? 0);
  const minutes = Number(m[2] ?? 0);
  const seconds = Number(m[3]);
  // "1:75" is not a time; a bare "75" is.
  if (m[2] !== undefined && seconds >= 60) return null;
  if (m[1] !== undefined && minutes >= 60) return null;
  return roundTenth(hours * 3600 + minutes * 60 + seconds);
}
