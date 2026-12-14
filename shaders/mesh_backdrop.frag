#include <flutter/runtime_effect.glsl>

uniform vec2 uResolution;
uniform float uTime;
uniform vec4 uColor0;
uniform vec4 uColor1;
uniform vec4 uColor2;
uniform vec4 uColor3;

out vec4 fragColor;

void main() {
  vec2 uv = FlutterFragCoord().xy / max(uResolution, vec2(1.0));
  float t = uTime * 0.22;

  vec2 p0 = vec2(0.25 + 0.18 * sin(t * 1.1), 0.28 + 0.16 * cos(t * 0.9));
  vec2 p1 = vec2(0.78 + 0.16 * cos(t * 0.8), 0.24 + 0.18 * sin(t * 1.2));
  vec2 p2 = vec2(0.22 + 0.17 * cos(t * 1.3), 0.78 + 0.15 * sin(t * 0.7));
  vec2 p3 = vec2(0.75 + 0.18 * sin(t * 0.95), 0.76 + 0.17 * cos(t * 1.15));

  float w0 = 1.0 / (0.08 + dot(uv - p0, uv - p0));
  float w1 = 1.0 / (0.08 + dot(uv - p1, uv - p1));
  float w2 = 1.0 / (0.08 + dot(uv - p2, uv - p2));
  float w3 = 1.0 / (0.08 + dot(uv - p3, uv - p3));
  float sumW = w0 + w1 + w2 + w3;

  vec3 col = (uColor0.rgb * w0 + uColor1.rgb * w1 + uColor2.rgb * w2 + uColor3.rgb * w3) / sumW;
  // Subtle Apple Music-style deep vignette & tonal contrast for readable lyrics
  float vignette = smoothstep(1.25, 0.2, length(uv - vec2(0.5)));
  col *= mix(0.48, 0.85, vignette);
  fragColor = vec4(col, 1.0);
}
