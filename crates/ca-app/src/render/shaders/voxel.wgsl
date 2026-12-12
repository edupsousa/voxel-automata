struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) i_position: vec3<f32>,
    @location(3) i_color: vec4<f32>,
    @location(4) i_scale: f32,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let world = v.position * v.i_scale + v.i_position;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    out.color = v.i_color;
    out.normal = v.normal;
    return out;
}

@fragment
fn fs_main(f: VertexOut) -> @location(0) vec4<f32> {
    let n = normalize(f.normal);
    let key = max(dot(n, normalize(vec3<f32>(0.45, 0.8, 0.4))), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.6, -0.2, -0.5))), 0.0);
    let light = 0.35 + 0.55 * key + 0.20 * fill;
    return vec4<f32>(f.color.rgb * light, f.color.a);
}
