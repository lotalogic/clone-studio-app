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
 * Prism: a WebGL2 iridescent liquid-glass nucleus surrounded by chromatic
 * acoustic rings and drifting caustics. Runs a single full-quad GLSL ES 3.00
 * fragment shader into a private offscreen WebGL2 canvas and composites it
 * onto the stage's 2D context so cross-fades, marks and overlays work as for
 * every other style. Falls back to a lightweight 2D canvas rendition when
 * WebGL2 is unavailable (e.g. headless checks or unsupported drivers).
 */
import {
  TAU,
  bandAt,
  clamp01,
  css,
  glowOf,
  mixRgb,
  presenceOf,
  setAlpha,
  toneOf,
  type Ctx2D,
  type Frame,
  type PresenceStyle,
  type Rgb,
} from '../visual';

const BAND_COUNT = 24;
/** Backing pixel cap per side: keeps 4K displays sharp while staying effortless at 60 FPS. */
const MAX_GL_DIM = 1024;

const VERT_SRC = `#version 300 es
precision highp float;
const vec2 POS[3] = vec2[3](
  vec2(-1.0, -1.0),
  vec2( 3.0, -1.0),
  vec2(-1.0,  3.0)
);
out vec2 vUv;
void main() {
  vec2 p = POS[gl_VertexID];
  vUv = p * 0.5 + 0.5;
  gl_Position = vec4(p, 0.0, 1.0);
}
`;

const FRAG_SRC = `#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform vec2  uResolution;
uniform float uTime;
uniform float uSpin;
uniform float uEnv;
uniform float uBreath;
uniform float uAlert;
uniform float uPresence;
uniform float uDark;
uniform float uReduced;
uniform float uSpeaking;
uniform float uListening;
uniform float uWorking;
uniform float uArmed;
uniform float uWorkSpeed;
uniform float uHollow;
uniform float uBands[24];

const float PI  = 3.14159265359;
const float TAU = 6.28318530718;

// --- 3D Simplex Noise (Ashima / Stefan Gustavson, MIT) ---------------------
vec4 permute(vec4 x) { return mod(((x * 34.0) + 1.0) * x, 289.0); }
vec4 taylorInvSqrt(vec4 r) { return 1.79284291400159 - 0.85373472095314 * r; }

float snoise(vec3 v) {
  const vec2 C = vec2(1.0 / 6.0, 1.0 / 3.0);
  const vec4 D = vec4(0.0, 0.5, 1.0, 2.0);

  vec3 i  = floor(v + dot(v, C.yyy));
  vec3 x0 = v - i + dot(i, C.xxx);

  vec3 g = step(x0.yzx, x0.xyz);
  vec3 l = 1.0 - g;
  vec3 i1 = min(g.xyz, l.zxy);
  vec3 i2 = max(g.xyz, l.zxy);

  vec3 x1 = x0 - i1 + C.xxx;
  vec3 x2 = x0 - i2 + C.yyy;
  vec3 x3 = x0 - D.yyy;

  i = mod(i, 289.0);
  vec4 p = permute(permute(permute(
             i.z + vec4(0.0, i1.z, i2.z, 1.0))
           + i.y + vec4(0.0, i1.y, i2.y, 1.0))
           + i.x + vec4(0.0, i1.x, i2.x, 1.0));

  float n_ = 1.0 / 7.0;
  vec3 ns = n_ * D.wyz - D.xzx;

  vec4 j = p - 49.0 * floor(p * ns.z * ns.z);

  vec4 x_ = floor(j * ns.z);
  vec4 y_ = floor(j - 7.0 * x_);

  vec4 x = x_ * ns.x + ns.yyyy;
  vec4 y = y_ * ns.x + ns.yyyy;
  vec4 h = 1.0 - abs(x) - abs(y);

  vec4 b0 = vec4(x.xy, y.xy);
  vec4 b1 = vec4(x.zw, y.zw);

  vec4 s0 = floor(b0) * 2.0 + 1.0;
  vec4 s1 = floor(b1) * 2.0 + 1.0;
  vec4 sh = -step(h, vec4(0.0));

  vec4 a0 = b0.xzyw + s0.xzyw * sh.xxyy;
  vec4 a1 = b1.xzyw + s1.xzyw * sh.zzww;

  vec3 p0 = vec3(a0.xy, h.x);
  vec3 p1 = vec3(a0.zw, h.y);
  vec3 p2 = vec3(a1.xy, h.z);
  vec3 p3 = vec3(a1.zw, h.w);

  vec4 norm = taylorInvSqrt(vec4(dot(p0, p0), dot(p1, p1), dot(p2, p2), dot(p3, p3)));
  p0 *= norm.x;
  p1 *= norm.y;
  p2 *= norm.z;
  p3 *= norm.w;

  vec4 m = max(0.6 - vec4(dot(x0, x0), dot(x1, x1), dot(x2, x2), dot(x3, x3)), 0.0);
  m = m * m;
  return 42.0 * dot(m * m, vec4(dot(p0, x0), dot(p1, x1), dot(p2, x2), dot(p3, x3)));
}

mat2 rot2(float a) {
  float c = cos(a);
  float s = sin(a);
  return mat2(c, -s, s, c);
}

// Smoothly samples the 24 audio bands around the circle (mirrored symmetrically
// with a slight twist so speech creates organic travelling wave bulges).
float sampleBand(float pos) {
  float x = clamp(pos, 0.0, 1.0) * 23.0;
  int i0 = int(floor(x));
  int i1 = min(23, i0 + 1);
  float f = fract(x);
  f = f * f * (3.0 - 2.0 * f);
  return mix(uBands[i0], uBands[i1], f);
}

float bandAround(float angle) {
  float u = abs(fract(angle / TAU + 0.5) * 2.0 - 1.0);
  return sampleBand(u);
}

// Rich thin-film iridescent palette inspired by cyan/cobalt/violet/coral-magenta/warm-gold.
vec3 prismPalette(float phase) {
  vec3 a = vec3(0.42, 0.50, 0.66);
  vec3 b = vec3(0.46, 0.36, 0.44);
  vec3 c = vec3(1.0, 1.0, 1.0);
  vec3 d = vec3(0.08, 0.36, 0.68);
  vec3 col = a + b * cos(TAU * (c * phase + d));
  return clamp(col, 0.0, 1.35);
}

// --- 3D Liquid-Glass Nucleus SDF -------------------------------------------
float coreRadius() {
  float voice = uSpeaking + 0.55 * uListening;
  return 0.215 * (1.0 + 0.045 * uBreath * (1.0 - voice) + 0.14 * uEnv * voice);
}

float sdNucleus(vec3 pos, float flowT, float energy) {
  float r = coreRadius();
  vec3 q = pos;
  q.xz *= rot2(flowT * 0.24);
  q.xy *= rot2(flowT * 0.14);

  // Smooth organic blown-glass undulations (low-frequency fluid lobes + subtle micro-ripple).
  float n1 = snoise(q * 2.4 + vec3(0.0, flowT * 0.32, -flowT * 0.20));
  float n2 = snoise(q * 4.8 - vec3(flowT * 0.42, 0.0, flowT * 0.26));
  float amp = (0.014 + 0.018 * energy) * (1.0 - 0.65 * uReduced);
  float disp = n1 * amp + n2 * amp * 0.24;
  return length(pos) - (r + disp);
}

vec3 calcNormal(vec3 pos, float flowT, float energy) {
  const float e = 0.0028;
  const vec2 k = vec2(1.0, -1.0);
  return normalize(
    k.xyy * sdNucleus(pos + k.xyy * e, flowT, energy) +
    k.yyx * sdNucleus(pos + k.yyx * e, flowT, energy) +
    k.yxy * sdNucleus(pos + k.yxy * e, flowT, energy) +
    k.xxx * sdNucleus(pos + k.xxx * e, flowT, energy)
  );
}

// Wraps any angle cleanly into [-PI, PI] so localized waves never seam at +-PI.
float wrapPi(float a) {
  return atan(sin(a), cos(a));
}

// Radial deformation of an outer acoustic ring at angle + time.
float ringRadius(float angle, float baseR, float flowT, float energy, float layer) {
  float b = bandAround(angle + layer * 0.35 + flowT * 0.12);
  float wave1 = sin(angle * 3.0 - flowT * (1.05 + 0.45 * layer) + layer * 1.4);
  float wave2 = sin(angle * 5.0 + flowT * 1.55 - layer * 2.1);
  float wave3 = sin(angle * 2.0 + flowT * 0.68 + layer * 0.8);
  // Seamless localized acoustic wave kink (like a vibrating holographic membrane).
  float kinkAngle = wrapPi(angle - (-2.75 + 0.32 * sin(flowT * 0.52 + layer)));
  float kinkEnv = exp(-3.4 * kinkAngle * kinkAngle);
  float kink = sin(kinkAngle * 4.2 + flowT * 2.1) * kinkEnv * (0.032 + 0.055 * (energy + b * 0.75));

  float motion = 1.0 - 0.75 * uReduced;
  float ripple = (wave1 * 0.013 + wave2 * 0.006 + wave3 * 0.010) * (0.65 + 1.15 * energy) * motion;
  float bandPush = b * (0.042 + 0.032 * uSpeaking + 0.022 * uListening) * (0.7 + 0.3 * sin(angle * 2.0 + layer));
  return baseR + ripple + bandPush + kink * motion;
}

void main() {
  // Centered square coordinates: r = 1.0 touches the shorter side of the canvas.
  vec2 uv = (gl_FragCoord.xy - 0.5 * uResolution) / (0.5 * min(uResolution.x, uResolution.y));
  float dist = length(uv);
  float angle = atan(uv.y, uv.x);

  float pace = 1.0 - 0.85 * uReduced;
  float spinRate = 1.0 + 0.65 * uWorking * uWorkSpeed + 0.45 * uSpeaking;
  float flowT = uSpin * spinRate + uTime * 0.18 * pace;
  float voice = clamp(uSpeaking + 0.75 * uListening + 0.35 * uWorking, 0.0, 1.0);
  float energy = clamp(uEnv * (0.45 + 0.95 * voice) + 0.25 * uWorking + 0.12 * uBreath, 0.0, 1.2);
  float bass = (uBands[0] + uBands[1] + uBands[2] + uBands[3]) * 0.25;
  float mid  = (uBands[6] + uBands[8] + uBands[10] + uBands[12]) * 0.25;
  float high = (uBands[16] + uBands[18] + uBands[20] + uBands[22]) * 0.25;

  vec3 col = vec3(0.0);
  float alpha = 0.0;

  // --- 1. Ambient atmospheric aurora cavity (between core and outer ring) ---
  float outerScale = 0.68 + 0.025 * uBreath + 0.045 * uEnv * voice;
  float cavityMask = smoothstep(outerScale * 1.38, outerScale * 0.45, dist);

  // Swirling violet/indigo top mist, cyan right glow, coral-pink lower-left warmth.
  vec2 rotUv = rot2(flowT * 0.14) * uv;
  float mist1 = snoise(vec3(rotUv * 2.6, flowT * 0.22)) * 0.5 + 0.5;
  float mist2 = snoise(vec3(rotUv * 4.2 + 2.3, -flowT * 0.19)) * 0.5 + 0.5;

  float topViolet   = smoothstep(-0.2, 0.9, uv.y) * exp(-2.2 * pow(uv.x, 2.0));
  float rightCyan   = smoothstep(-0.15, 0.85, uv.x) * exp(-1.6 * pow(uv.y + 0.1, 2.0));
  float leftMagenta = smoothstep(-0.1, 0.85, -uv.x * 0.75 - uv.y * 0.65);
  float topGold     = smoothstep(0.2, 0.95, uv.y) * exp(-4.5 * pow(uv.x - 0.08, 2.0));

  vec3 cavityCol =
      vec3(0.46, 0.30, 0.95) * topViolet   * (0.28 + 0.26 * mist1)
    + vec3(0.08, 0.64, 0.98) * rightCyan   * (0.34 + 0.28 * mist2)
    + vec3(0.96, 0.34, 0.56) * leftMagenta * (0.26 + 0.28 * mist1)
    + vec3(1.00, 0.86, 0.48) * topGold     * (0.24 + 0.22 * mist2);

  // Subtle radial darkening inside the cavity right behind the bright rings.
  float innerShade = smoothstep(0.18, 0.58, dist) * smoothstep(outerScale * 1.18, outerScale * 0.78, dist);
  float cavityStrength = (0.42 + 0.38 * energy + 0.18 * uSpeaking) * cavityMask * (0.45 + 0.75 * innerShade);
  col += cavityCol * cavityStrength;
  alpha = max(alpha, clamp(cavityStrength * 0.65, 0.0, 0.85));

  // --- 2. Drifting caustic wisps & subtle interference flecks in the cavity --
  float wispBand = smoothstep(0.24, 0.36, dist) * smoothstep(outerScale * 0.96, outerScale * 0.62, dist);
  if (wispBand > 0.001) {
    vec2 wUv = rot2(-flowT * 0.18) * uv;
    float wN1 = snoise(vec3(wUv * 9.5, flowT * 0.32));
    float wN2 = snoise(vec3(wUv * 18.0 + 4.1, -flowT * 0.42));
    float patches = smoothstep(0.46, 0.82, wN1 * 0.65 + wN2 * 0.45);
    // Fine vertical shimmer ribs inside caustic patches (as in optical diffraction).
    float ribs = 0.55 + 0.45 * sin(uv.x * 160.0 + wN1 * 6.0);
    float wisp = patches * ribs * wispBand * (0.28 + 0.45 * (energy + high * 0.8));
    vec3 wispCol = mix(vec3(0.65, 0.88, 1.0), vec3(0.95, 0.72, 0.96), 0.5 + 0.5 * sin(angle * 2.0 + flowT));
    col += wispCol * wisp;
    alpha = max(alpha, wisp * 0.75);
  }

  // --- 3. Outer Concentric Iridescent Acoustic Rings (Chromatic Dispersion) --
  // Three interwoven holographic ribbons with RGB channel dispersion.
  vec3 ringAccum = vec3(0.0);
  float ringAlpha = 0.0;

  for (int i = 0; i < 3; i++) {
    float fi = float(i);
    float rBase = outerScale * (0.94 + fi * 0.055);
    float spread = (0.011 + 0.012 * energy + 0.008 * uSpeaking) * (1.0 + 0.35 * fi);

    float rR = ringRadius(angle + 0.025 * (fi - 1.0), rBase + spread, flowT, energy, fi);
    float rG = ringRadius(angle,                      rBase,          flowT, energy, fi);
    float rB = ringRadius(angle - 0.025 * (fi - 1.0), rBase - spread, flowT, energy, fi);

    float dR = abs(dist - rR);
    float dG = abs(dist - rG);
    float dB = abs(dist - rB);

    // Sharp luminous filament + broad soft prismatic aura.
    float sharp = 52.0 - fi * 8.0;
    float soft  = 11.5 - fi * 1.5;

    vec3 filament = vec3(
      exp(-dR * sharp),
      exp(-dG * sharp),
      exp(-dB * sharp)
    );
    vec3 aura = vec3(
      exp(-dR * soft),
      exp(-dG * soft),
      exp(-dB * soft)
    );

    // Angular iridescent sweep: gold crest top, cyan-blue upper-left & right,
    // rose-coral lower-left, subtle lavender transitions.
    float huePos = fract(angle / TAU + 0.18 + flowT * 0.045 * (1.0 + 0.5 * uWorking) + fi * 0.14);
    vec3 spectral = prismPalette(huePos);
    // Boost warm gold at top crest and coral-pink on lower-left arc.
    spectral = mix(spectral, vec3(1.05, 0.90, 0.55), topGold * 0.58);
    spectral = mix(spectral, vec3(1.05, 0.38, 0.58), leftMagenta * 0.48 * (1.0 - fi * 0.18));
    spectral = mix(spectral, vec3(0.28, 0.84, 1.12), rightCyan * 0.45);

    // Listening cools slightly toward electric cyan/ice; working adds violet depth.
    spectral = mix(spectral, vec3(0.45, 0.85, 1.10), uListening * 0.32);
    spectral = mix(spectral, vec3(0.65, 0.48, 1.12), uWorking * 0.25);

    // Angular shimmer breaks rings gently into organic light arcs.
    float arcMod = 0.68 + 0.32 * sin(angle * (2.0 + fi) - flowT * (0.9 + 0.3 * fi) + fi * 2.1);
    float weight = (i == 0 ? 0.95 : i == 1 ? 0.72 : 0.48) * arcMod;

    vec3 layerCol = (filament * (0.75 + 0.55 * energy) + aura * (0.34 + 0.28 * energy)) * spectral * weight;
    // White-hot core on the sharpest crest.
    float crest = pow(max(filament.r, max(filament.g, filament.b)), 2.2) * (0.45 + 0.45 * mid) * weight;
    layerCol += vec3(0.92, 0.97, 1.0) * crest;

    ringAccum += layerCol;
    ringAlpha = max(ringAlpha, clamp(length(layerCol) * 0.78, 0.0, 1.0));
  }

  // Subtle inward/outward travelling acoustic echo ring when listening or speaking.
  if (uSpeaking + uListening > 0.02) {
    float echoPhase = fract(uSpin * (uSpeaking > uListening ? 0.52 : -0.45));
    float echoR = mix(coreRadius() * 1.25, outerScale * 1.06, echoPhase);
    float echoFade = sin(echoPhase * PI) * (0.22 + 0.38 * uEnv) * (uSpeaking + 0.6 * uListening);
    float dEcho = abs(dist - echoR);
    float echoGlow = exp(-dEcho * 38.0) * echoFade;
    vec3 echoCol = mix(vec3(0.35, 0.82, 1.0), vec3(0.98, 0.52, 0.78), uSpeaking);
    ringAccum += echoCol * echoGlow;
    ringAlpha = max(ringAlpha, echoGlow);
  }

  col += ringAccum;
  alpha = max(alpha, ringAlpha);

  // --- 4. 3D Raymarched Liquid-Glass Nucleus ---------------------------------
  // Continuous soft halo around the core (no bounding-radius cutoff seam).
  float coreHalo = exp(-max(0.0, dist - coreRadius() * 0.92) * 8.5) * (0.42 + 0.30 * energy);
  vec3 coreHaloCol = mix(vec3(0.12, 0.56, 1.0), vec3(1.0, 0.46, 0.78), smoothstep(-0.14, 0.20, uv.x - uv.y * 0.35));
  col += coreHaloCol * coreHalo;
  alpha = max(alpha, coreHalo * 0.82);

  float boundR = coreRadius() + 0.085;
  if (dist < boundR * 1.25) {
    // Raymarch camera looking at origin from z = 1.65.
    vec3 ro = vec3(0.0, 0.0, 1.65);
    vec3 rd = normalize(vec3(uv, -1.65));

    // Analytical bounding sphere intersection for speed.
    float bDot = dot(ro, rd);
    float cDot = dot(ro, ro) - boundR * boundR;
    float disc = bDot * bDot - cDot;

    if (disc > 0.0) {
      float tMin = max(0.0, -bDot - sqrt(disc));
      float tMax = -bDot + sqrt(disc);
      float t = tMin;
      float minD = 1e9;
      float tClosest = tMin;
      bool hit = false;
      for (int s = 0; s < 32; s++) {
        vec3 p = ro + rd * t;
        float d = sdNucleus(p, flowT, energy);
        if (d < minD) {
          minD = d;
          tClosest = t;
        }
        if (d < 0.0008) {
          hit = true;
          break;
        }
        t += d * 0.80;
        if (t > tMax) break;
      }

      // Anti-aliased silhouette coverage (eliminates jagged 1px raymarch edge).
      float pxSize = 2.0 / min(uResolution.x, uResolution.y);
      float aaWidth = pxSize * 1.8;
      float coverage = hit ? 1.0 : smoothstep(aaWidth, 0.0, minD);

      if (coverage > 0.001) {
        vec3 p = ro + rd * (hit ? t : tClosest);
        vec3 N = calcNormal(p, flowT, energy);
        vec3 V = -rd;

        float ndv = clamp(dot(N, V), 0.0, 1.0);
        float fresnel = pow(1.0 - ndv, 2.2);
        float rimSharp = pow(1.0 - ndv, 4.6);

        // Internal swirling liquid-blue volume & silk caustic folds.
        vec3 innerP = p * 4.4 + N * 0.30;
        innerP.xz *= rot2(flowT * 0.30);
        float v1 = snoise(innerP + vec3(0.0, flowT * 0.38, 0.0));
        float v2 = snoise(innerP * 1.75 - vec3(flowT * 0.25, v1 * 0.65, flowT * 0.22));
        float veins = pow(clamp(1.0 - abs(v2), 0.0, 1.0), 3.6);
        float depthFold = smoothstep(-0.38, 0.68, v1);

        // Deep sapphire heart -> glowing cerulean -> luminous cyan caustic ribbons.
        vec3 deepBlue   = vec3(0.02, 0.16, 0.56);
        vec3 midBlue    = vec3(0.05, 0.44, 0.96);
        vec3 brightCyan = vec3(0.45, 0.90, 1.08);

        // When a provider icon sits at the centre (uHollow -> 1), hollow out
        // the core facing the viewer into a translucent dark-glass capsule while
        // preserving the luminous 3D Fresnel membrane and rim caustics.
        float centerClear = pow(ndv, 1.35) * uHollow;

        vec3 body = mix(deepBlue, midBlue, depthFold * 0.82 + 0.18 * ndv);
        body += brightCyan * veins * (0.42 + 0.38 * energy + 0.22 * bass) * mix(1.0, 0.18, centerClear);
        body *= mix(1.0, 0.20, centerClear);

        // Specular liquid-glass highlights (softened over the centre when hollow).
        vec3 L1 = normalize(vec3(-0.42, 0.80, 0.52));
        vec3 L2 = normalize(vec3(0.84, -0.30, 0.46));
        float spec1 = pow(max(dot(reflect(-L1, N), V), 0.0), 26.0) * mix(1.0, 0.35, centerClear);
        float spec2 = pow(max(dot(reflect(-L2, N), V), 0.0), 14.0) * mix(1.0, 0.45, centerClear);

        // Iridescent thin-film rim: icy cyan on left/top, luminous rose-magenta & peach-gold on right.
        float rightBias = smoothstep(-0.10, 0.62, N.x * 0.88 - N.y * 0.30);
        vec3 rimLeft  = vec3(0.66, 0.95, 1.18);
        vec3 rimRight = vec3(1.18, 0.50, 0.82);
        vec3 rimWarm  = vec3(1.12, 0.88, 0.66);
        vec3 rimCol   = mix(rimLeft, rimRight, rightBias);
        rimCol = mix(rimCol, rimWarm, smoothstep(0.32, 0.84, N.x * 0.55 + N.y * 0.55) * 0.48);

        vec3 glass = body * (0.76 + 0.24 * (1.0 - fresnel));
        glass += rimCol * fresnel * (1.28 + 0.35 * energy + 0.16 * uHollow);
        glass += vec3(0.96, 0.99, 1.0) * rimSharp * (1.02 + 0.14 * uHollow);
        glass += vec3(0.78, 0.96, 1.0) * spec1 * 0.88;
        glass += vec3(1.12, 0.58, 0.84) * spec2 * 0.85;

        // Smooth edge blend using subpixel AA coverage; translucency opens the
        // hollow centre cleanly for the provider icon drawn over it.
        float coreOpacity = mix(0.86, 0.48, centerClear);
        col = mix(col, mix(col * 0.28 + glass, glass, coreOpacity), coverage);
        alpha = max(alpha, coverage * clamp(mix(0.82, 0.55, centerClear) + 0.45 * fresnel, 0.0, 1.0));
      }
    }
  }

  // --- 5. Alert tint, edge vignette fade, theme & presence scaling -----------
  if (uAlert > 0.005) {
    vec3 dangerCol = vec3(1.0, 0.36, 0.40);
    col = mix(col, dangerCol * (0.45 + 0.85 * length(col) * 0.6), uAlert * 0.72);
  }

  // Soft radial fade near the canvas edge so the aura never clips against the square.
  float edgeFade = smoothstep(1.0, 0.82, dist);
  col *= edgeFade;
  alpha *= edgeFade;

  // Light theme: slightly gentler glow, crisp chromatic contrast.
  float themeGain = mix(0.86, 1.0, uDark);
  col *= themeGain * uPresence;
  alpha = clamp(alpha * uPresence, 0.0, 1.0);

  // Soft filmic tone curve so highlights bloom cleanly without harsh clipping.
  col = col / (1.0 + col * 0.32);

  // Premultiplied alpha output for clean compositing onto the stage 2D canvas.
  float outA = clamp(max(alpha, max(col.r, max(col.g, col.b))), 0.0, 1.0);
  fragColor = vec4(col, outA);
}
`;

interface GlState {
  canvas: HTMLCanvasElement;
  gl: WebGL2RenderingContext;
  program: WebGLProgram;
  vao: WebGLVertexArrayObject | null;
  lost: boolean;
  u: {
    resolution: WebGLUniformLocation | null;
    time: WebGLUniformLocation | null;
    spin: WebGLUniformLocation | null;
    env: WebGLUniformLocation | null;
    breath: WebGLUniformLocation | null;
    alert: WebGLUniformLocation | null;
    presence: WebGLUniformLocation | null;
    dark: WebGLUniformLocation | null;
    reduced: WebGLUniformLocation | null;
    speaking: WebGLUniformLocation | null;
    listening: WebGLUniformLocation | null;
    working: WebGLUniformLocation | null;
    armed: WebGLUniformLocation | null;
    workSpeed: WebGLUniformLocation | null;
    hollow: WebGLUniformLocation | null;
    bands: WebGLUniformLocation | null;
  };
  onLost: (e: Event) => void;
  onRestored: () => void;
}

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const sh = gl.createShader(type);
  if (!sh) return null;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh);
    return null;
  }
  return sh;
}

function initGl(): GlState | null {
  if (typeof document === 'undefined' || typeof document.createElement !== 'function') return null;
  const canvas = document.createElement('canvas');
  if (typeof canvas.getContext !== 'function') return null;
  const gl = canvas.getContext('webgl2', {
    alpha: true,
    premultipliedAlpha: true,
    antialias: false,
    depth: false,
    stencil: false,
    preserveDrawingBuffer: false,
  }) as WebGL2RenderingContext | null;
  if (!gl) return null;

  const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
  if (!vs || !fs) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    return null;
  }
  const program = gl.createProgram();
  if (!program) {
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return null;
  }
  gl.attachShader(program, vs);
  gl.attachShader(program, fs);
  gl.linkProgram(program);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }

  const vao = gl.createVertexArray();
  const state: GlState = {
    canvas,
    gl,
    program,
    vao,
    lost: false,
    u: {
      resolution: gl.getUniformLocation(program, 'uResolution'),
      time: gl.getUniformLocation(program, 'uTime'),
      spin: gl.getUniformLocation(program, 'uSpin'),
      env: gl.getUniformLocation(program, 'uEnv'),
      breath: gl.getUniformLocation(program, 'uBreath'),
      alert: gl.getUniformLocation(program, 'uAlert'),
      presence: gl.getUniformLocation(program, 'uPresence'),
      dark: gl.getUniformLocation(program, 'uDark'),
      reduced: gl.getUniformLocation(program, 'uReduced'),
      speaking: gl.getUniformLocation(program, 'uSpeaking'),
      listening: gl.getUniformLocation(program, 'uListening'),
      working: gl.getUniformLocation(program, 'uWorking'),
      armed: gl.getUniformLocation(program, 'uArmed'),
      workSpeed: gl.getUniformLocation(program, 'uWorkSpeed'),
      hollow: gl.getUniformLocation(program, 'uHollow'),
      bands: gl.getUniformLocation(program, 'uBands'),
    },
    onLost: (e: Event) => {
      e.preventDefault();
      state.lost = true;
    },
    onRestored: () => {
      state.lost = false;
    },
  };
  if (typeof canvas.addEventListener === 'function') {
    canvas.addEventListener('webglcontextlost', state.onLost);
    canvas.addEventListener('webglcontextrestored', state.onRestored);
  }
  return state;
}

const CYAN: Rgb = [68, 206, 255];
const COBALT: Rgb = [22, 92, 224];
const MAGENTA: Rgb = [242, 96, 152];
const GOLD: Rgb = [255, 224, 132];

/** Lightweight 2D fallback used in headless checks or environments without WebGL2. */
function drawFallback2D(ctx: Ctx2D, f: Frame) {
  const S = Math.min(f.w, f.h);
  const cx = f.w / 2;
  const cy = f.h / 2;
  const pres = presenceOf(f);
  const glow = glowOf(f);
  const w = f.weights;
  const voice = w.speaking + 0.6 * w.listening;
  const coreR = S * 0.105 * (1 + 0.05 * f.breath * (1 - voice) + 0.16 * f.env * voice);
  const ringR = S * 0.34 * (1 + 0.025 * f.breath + 0.045 * f.env * voice);
  const tone = toneOf(f);

  // Outer prismatic rings with slight R/G/B radial offsets.
  const channels: [Rgb, number][] = [
    [mixRgb(MAGENTA, tone, f.alert * 0.5), 1.02],
    [CYAN, 1.0],
    [GOLD, 0.98],
  ];
  ctx.lineWidth = Math.max(1.2, S * 0.008);
  for (const [col, scale] of channels) {
    ctx.strokeStyle = css(col);
    setAlpha(ctx, f, 0.52 * glow * pres);
    ctx.beginPath();
    const n = 72;
    for (let i = 0; i <= n; i++) {
      const a = (i / n) * TAU;
      const b = bandAt(f.bands, Math.abs(((i / n) * 2) - 1));
      const r = ringR * scale * (1 + 0.06 * b + 0.02 * Math.sin(a * 3 - f.spin * 1.4));
      const x = cx + Math.cos(a) * r;
      const y = cy + Math.sin(a) * r;
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.closePath();
    ctx.stroke();
  }

  // Translucent blue nucleus with bright cyan/magenta rim (hollowed when a brain mark sits inside).
  const grad = ctx.createRadialGradient(cx - coreR * 0.25, cy - coreR * 0.25, coreR * 0.1, cx, cy, coreR);
  grad.addColorStop(0, css(CYAN, 0.95 * (1 - 0.82 * f.hollow)));
  grad.addColorStop(0.55, css(COBALT, 0.9 * (1 - 0.65 * f.hollow)));
  grad.addColorStop(1, css(MAGENTA, 0.85));
  ctx.fillStyle = grad;
  setAlpha(ctx, f, 0.9 * pres);
  ctx.beginPath();
  ctx.arc(cx, cy, coreR, 0, TAU);
  ctx.fill();
}

export function createPrism(): PresenceStyle {
  let glState: GlState | null | undefined;
  const bandBuf = new Float32Array(BAND_COUNT);

  const dispose = () => {
    if (!glState) return;
    const {canvas, gl, program, vao, onLost, onRestored} = glState;
    if (typeof canvas.removeEventListener === 'function') {
      canvas.removeEventListener('webglcontextlost', onLost);
      canvas.removeEventListener('webglcontextrestored', onRestored);
    }
    if (!gl.isContextLost()) {
      if (vao) gl.deleteVertexArray(vao);
      gl.deleteProgram(program);
    }
    glState = null;
  };

  return {
    id: 'prism',
    draw(ctx: Ctx2D, f: Frame) {
      if (glState === undefined) glState = initGl();
      if (!glState || glState.lost || glState.gl.isContextLost()) {
        drawFallback2D(ctx, f);
        return;
      }

      const dpr = typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 2) : 1;
      const pw = Math.max(1, Math.min(MAX_GL_DIM, Math.round(f.w * dpr)));
      const ph = Math.max(1, Math.min(MAX_GL_DIM, Math.round(f.h * dpr)));
      const {canvas, gl, program, vao, u} = glState;
      if (canvas.width !== pw || canvas.height !== ph) {
        canvas.width = pw;
        canvas.height = ph;
      }

      const srcLen = f.bands.length;
      for (let i = 0; i < BAND_COUNT; i++) {
        bandBuf[i] = srcLen === BAND_COUNT ? f.bands[i] : bandAt(f.bands, i / (BAND_COUNT - 1));
      }

      gl.viewport(0, 0, pw, ph);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(program);
      if (vao) gl.bindVertexArray(vao);

      gl.uniform2f(u.resolution, pw, ph);
      gl.uniform1f(u.time, f.t);
      gl.uniform1f(u.spin, f.spin);
      gl.uniform1f(u.env, f.env);
      gl.uniform1f(u.breath, f.breath);
      gl.uniform1f(u.alert, f.alert);
      gl.uniform1f(u.presence, presenceOf(f));
      gl.uniform1f(u.dark, f.palette.dark ? 1 : 0);
      gl.uniform1f(u.reduced, f.reduced ? 1 : 0);
      gl.uniform1f(u.speaking, f.weights.speaking);
      gl.uniform1f(u.listening, f.weights.listening);
      gl.uniform1f(u.working, f.weights.working);
      gl.uniform1f(u.armed, f.weights.armed);
      gl.uniform1f(u.workSpeed, f.workSpeed);
      gl.uniform1f(u.hollow, f.hollow);
      gl.uniform1fv(u.bands, bandBuf);

      gl.drawArrays(gl.TRIANGLES, 0, 3);
      if (vao) gl.bindVertexArray(null);

      // Composite premultiplied WebGL2 output cleanly over the 2D stage canvas.
      ctx.globalCompositeOperation = 'source-over';
      ctx.globalAlpha = clamp01(f.opacity);
      ctx.drawImage(canvas, 0, 0, f.w, f.h);
    },
    destroy: dispose,
  };
}
