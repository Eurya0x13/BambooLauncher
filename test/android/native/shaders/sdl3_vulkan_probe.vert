#version 450

layout(set = 0, binding = 0) uniform Params { vec4 tint; } params;
layout(location = 0) in vec4 instance_color;
layout(location = 0) out vec4 color;

void main() {
    const vec2 triangle[3] = vec2[3](vec2(-0.3, -0.3), vec2(0.3, -0.3), vec2(0.0, 0.3));
    const vec3 corners[4] = vec3[4](vec3(1, 0, 0), vec3(0, 1, 0), vec3(0, 0, 1), vec3(1, 1, 0));
    int column = gl_VertexIndex < 3 ? 0 : 1;
    int row = gl_InstanceIndex == 0 ? 0 : 1;
    vec2 center = vec2(float(column), float(row)) - vec2(0.5);
    gl_Position = vec4(center + triangle[gl_VertexIndex % 3], 0.0, 1.0);
    vec3 marker = corners[row * 2 + column];
    color = vec4(instance_color.rgb * (params.tint.r > 0.5 ? marker : marker.gbr), 1.0);
}
