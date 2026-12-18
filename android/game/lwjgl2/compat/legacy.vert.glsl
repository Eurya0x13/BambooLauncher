#ifndef BAMBOO_SPECIALIZED
#define BAMBOO_TEXTURE_MASK 7
#define BAMBOO_LIGHTING 1
#define BAMBOO_FOG 1
#endif

layout(location = 0) in vec4 position;
layout(location = 1) in vec4 color;
uniform mat4 mvp;

#if BAMBOO_FOG
uniform mat4 modelView;
out float fogDepth;
#endif

#if BAMBOO_LIGHTING
layout(location = 5) in vec3 normal;
uniform mat3 normalMatrix;
uniform ivec4 options; // z holds the lighting flags
uniform vec4 globalAmbient;
uniform vec4 lightDirection[2]; // w is the enabled flag
uniform vec4 lightAmbient[2];
uniform vec4 lightDiffuse[2];
#endif

#if !defined(BAMBOO_SPECIALIZED) || !BAMBOO_FLAT
out vec4 smoothColor;
#endif
#if !defined(BAMBOO_SPECIALIZED) || BAMBOO_FLAT
flat out vec4 flatColor;
#endif

#if BAMBOO_TEXTURE_MASK & 1
layout(location = 2) in vec4 texcoord;
uniform mat4 textureMatrix0;
out vec2 uv0;
#endif
#if BAMBOO_TEXTURE_MASK & 2
layout(location = 3) in vec4 lightCoord;
uniform mat4 textureMatrix1;
out vec2 uv1;
#endif
#if BAMBOO_TEXTURE_MASK & 4
layout(location = 4) in vec4 auxiliaryCoord;
uniform mat4 textureMatrix2;
out vec2 uv2;
#endif

void main() {
    gl_Position = mvp * position;
    vec4 shaded = color;
#if BAMBOO_LIGHTING
#ifndef BAMBOO_SPECIALIZED
    if ((options.z & 1) != 0)
#endif
    {
        vec3 n = normalMatrix * normal;
        if ((options.z & 2) != 0 && dot(n, n) > 0.0) n = normalize(n);
        vec3 materialAmbient = (options.z & 4) != 0 ? color.rgb : vec3(0.2);
        vec4 materialDiffuse = (options.z & 16) != 0 ? color : vec4(0.8, 0.8, 0.8, 1.0);
        shaded = vec4(globalAmbient.rgb * materialAmbient, materialDiffuse.a);
        for (int i = 0; i < 2; ++i) {
            if (lightDirection[i].w == 0.0) continue;
            float diffuse = max(dot(n, lightDirection[i].xyz), 0.0);
            shaded.rgb += materialAmbient * lightAmbient[i].rgb
                + diffuse * materialDiffuse.rgb * lightDiffuse[i].rgb;
        }
    }
#endif
    shaded = clamp(shaded, 0.0, 1.0);
#if !defined(BAMBOO_SPECIALIZED) || !BAMBOO_FLAT
    smoothColor = shaded;
#endif
#if !defined(BAMBOO_SPECIALIZED) || BAMBOO_FLAT
    flatColor = shaded;
#endif
#if BAMBOO_TEXTURE_MASK & 1
    uv0 = (textureMatrix0 * texcoord).xy;
#endif
#if BAMBOO_TEXTURE_MASK & 2
    uv1 = (textureMatrix1 * lightCoord).xy;
#endif
#if BAMBOO_TEXTURE_MASK & 4
    uv2 = (textureMatrix2 * auxiliaryCoord).xy;
#endif
#if BAMBOO_FOG
    fogDepth = abs((modelView * position).z);
#endif
}
