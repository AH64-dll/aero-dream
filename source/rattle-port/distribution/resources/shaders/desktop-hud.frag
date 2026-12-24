#version 330 core
uniform sampler2D hud;
uniform int origin;
uniform bool dim;
out vec4 color;
void main() {
    vec4 ink = texelFetch(hud, ivec2(int(gl_FragCoord.x), origin - int(gl_FragCoord.y)), 0);
    if (ink.a == 0.0 || (ink.a < 0.9) != dim) discard;
    color = ink;
}
