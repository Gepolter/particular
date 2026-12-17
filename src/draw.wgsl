struct VertexInput {
    @location(0) pos: vec2<f32>,
}

struct InstanceInput {
    @location(1) pos: vec2<f32>,
    @location(2) vel: vec2<f32>,
    @location(3) color: i32,
}

struct SimParams {
    global_speed: f32,
    dt: f32,
    friction: f32,
    r_max: f32,
    aspect_ratio: f32,
    softness: f32,
    _pad1: f32,
    _pad2: f32,
    matrix: array<vec4<f32>, 9>,
    colors: array<vec4<f32>, 6>,
    sizes: array<vec4<f32>, 2>,
}

@group(0) @binding(0) var<uniform> params: SimParams;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
}

@vertex
fn vs_main(model: VertexInput, instance: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    
    // Scale must map well to r_min which is r_max(0.2) * 0.15 = 0.03
    let scale = 0.015 * params.sizes[instance.color / 4][instance.color % 4];
    
    let projected_pos_x = (instance.pos.x + model.pos.x * scale) / params.aspect_ratio;
    let projected_pos_y = instance.pos.y + model.pos.y * scale;
    let projected_pos = vec2<f32>(projected_pos_x, projected_pos_y);
    
    out.clip_position = vec4<f32>(projected_pos, 0.0, 1.0);
    out.uv = model.pos;
    
    // Use dynamic colors from parameters
    out.color = params.colors[instance.color];

    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let dist = length(in.uv);
    if (dist > 1.0) {
        discard;
    }
    // Very smooth radial gradient for soft "cell" appearance
    // Starts solid in center, decays to 0 smoothly at edge
    let alpha = select(1.0, pow(max(1.0 - dist, 0.00001), params.softness * 3.0), params.softness > 0.0);
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}
