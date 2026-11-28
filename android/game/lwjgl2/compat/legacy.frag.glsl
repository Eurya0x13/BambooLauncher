#ifndef BAMBOO_SPECIALIZED
#define BAMBOO_TEXTURE_MASK 7
#define BAMBOO_REPLACE_MASK options.y
#define BAMBOO_FOG 1
#define BAMBOO_ALPHA 1
#define USE_TEXTURE(bit) ((options.x & (bit)) != 0)
#define FOG_MODE fogParams.w
#else
#define USE_TEXTURE(bit) true
#define FOG_MODE float(BAMBOO_FOG)
#endif

#if !defined(BAMBOO_SPECIALIZED) || !BAMBOO_FLAT
in vec4 smoothColor;
#endif
#if !defined(BAMBOO_SPECIALIZED) || BAMBOO_FLAT
flat in vec4 flatColor;
#endif

#if BAMBOO_TEXTURE_MASK & 1
in vec2 uv0;
uniform sampler2D image0;
#endif
#if BAMBOO_TEXTURE_MASK & 2
in vec2 uv1;
uniform sampler2D image1;
#endif
#if BAMBOO_TEXTURE_MASK & 4
in vec2 uv2;
uniform sampler2D image2;
#endif
#if !defined(BAMBOO_SPECIALIZED) || BAMBOO_ALPHA
uniform ivec4 options;
#endif
#if BAMBOO_FOG
in float fogDepth;
uniform vec4 fogParams; // Mode zero disables fog.
uniform vec4 fogColor;
#endif
#if BAMBOO_ALPHA
uniform float alphaRef;
#endif

#if BAMBOO_FOG
float exponentialFog(bool squared) {
    // An extremely high density can overflow the pre-scaled coefficient.
    bool scaled = !isinf(fogParams.z);
    float term = (scaled ? fogParams.z : fogParams.x) * fogDepth;
    float exponent = squared ? -(term * term) : -term;
    return scaled ? exp2(exponent) : exp(exponent);
}

float linearFog() {
    // Subtract first to preserve precision when start and end are close.
    float delta = fogParams.x - fogDepth;
    if (fogParams.y != 0.0) return delta * fogParams.y;
    if (fogParams.x == fogParams.z) return float(fogDepth < fogParams.x);
    return delta / (fogParams.x - fogParams.z);
}
#endif

out vec4 outputColor;

#if BAMBOO_TEXTURE_MASK
vec4 applyTexture(vec4 base, vec4 texel, bool replaceColor) {
    return replaceColor ? texel : base * texel;
}
#define REPLACE_TEXTURE(bit) ((BAMBOO_REPLACE_MASK & (bit)) != 0)
#endif

#if BAMBOO_ALPHA
bool alphaPass(float alpha) {
    switch (options.w) {
        case 0: return false;
        case 1: return alpha < alphaRef;
        case 2: return alpha == alphaRef;
        case 3: return alpha <= alphaRef;
        case 4: return alpha > alphaRef;
        case 5: return alpha != alphaRef;
        case 6: return alpha >= alphaRef;
        default: return true;
    }
}
#endif

void main() {
#ifndef BAMBOO_SPECIALIZED
    vec4 color = (options.z & 8) != 0 ? flatColor : smoothColor;
#elif BAMBOO_FLAT
    vec4 color = flatColor;
#else
    vec4 color = smoothColor;
#endif
#if BAMBOO_TEXTURE_MASK & 1
    if (USE_TEXTURE(1)) color = applyTexture(color, texture(image0, uv0), REPLACE_TEXTURE(1));
#endif
#if BAMBOO_TEXTURE_MASK & 2
    if (USE_TEXTURE(2)) color = applyTexture(color, texture(image1, uv1), REPLACE_TEXTURE(2));
#endif
#if BAMBOO_TEXTURE_MASK & 4
    if (USE_TEXTURE(4)) color = applyTexture(color, texture(image2, uv2), REPLACE_TEXTURE(4));
#endif
#if BAMBOO_ALPHA
    if (!alphaPass(color.a)) discard;
#endif
#if BAMBOO_FOG
    if (FOG_MODE != 0.0) {
        float factor;
        if (FOG_MODE == 1.0) factor = exponentialFog(false);
        else if (FOG_MODE == 2.0) factor = exponentialFog(true);
        else factor = linearFog();
        color.rgb = mix(fogColor.rgb, color.rgb, clamp(factor, 0.0, 1.0));
    }
#endif
    outputColor = color;
}
