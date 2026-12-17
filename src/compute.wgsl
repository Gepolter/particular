struct Particle {
    pos: vec2<f32>,
    vel: vec2<f32>,
    color: i32,
    _pad0: i32,
    _pad1: i32,
    _pad2: i32,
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
@group(0) @binding(1) var<storage, read> particlesSrc: array<Particle>;
@group(0) @binding(2) var<storage, read_write> particlesDst: array<Particle>;

fn get_attraction(color1: i32, color2: i32) -> f32 {
    let index = color1 * 6 + color2;
    let vec_idx = index / 4;
    let comp_idx = index % 4;
    return params.matrix[vec_idx][comp_idx];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) GlobalInvocationID: vec3<u32>) {
    let index = GlobalInvocationID.x;
    if (index >= arrayLength(&particlesSrc)) {
        return;
    }

    var p = particlesSrc[index];
    if (params.global_speed == 0.0) {
        particlesDst[index] = p;
        return;
    }
    var force = vec2<f32>(0.0);

    let r_max = params.r_max;
    let r_min = r_max * 0.15; // Increased r_min to make particles physically larger compared to r_max

    for (var i = 0u; i < arrayLength(&particlesSrc); i = i + 1u) {
        if (i == index) { continue; }
        let other = particlesSrc[i];
        
        // Toroidal (wrap-around) distance calculation
        var dir = other.pos - p.pos;
        
        // Wrap X around the domain [-aspect, aspect] (width 2.0 * aspect)
        if (dir.x > params.aspect_ratio) { dir.x -= 2.0 * params.aspect_ratio; }
        else if (dir.x < -params.aspect_ratio) { dir.x += 2.0 * params.aspect_ratio; }
        
        // Wrap Y around [-1.0, 1.0] (height 2.0)
        if (dir.y > 1.0) { dir.y -= 2.0; }
        else if (dir.y < -1.0) { dir.y += 2.0; }
        
        let dist = length(dir);
        
        if (dist > 0.0 && dist < r_max) {
            let ndir = dir / dist;
            let f = get_attraction(p.color, other.color);
            
            if (dist < r_min) {
                // Strict linear repulsion like physical spheres
                let repulsion = 1.0 - (dist / r_min);
                force -= ndir * repulsion * 2.0; // Strong constant for repulsion
            } else {
                // Smooth bell curve for attraction/repulsion
                let t = (dist - r_min) / (r_max - r_min); // 0.0 to 1.0
                // We want force to be 0 at t=0, 1 at t=0.5, and 0 at t=1
                let bell = 1.0 - abs(t * 2.0 - 1.0);
                force += ndir * f * bell;
            }
        }
    }

    // Velocity update with damping (friction)
    // The force multiplier determines how responsive particles are to the attraction fields
    let dt = params.dt * params.global_speed;
    p.vel = p.vel * pow(params.friction, params.global_speed) + force * dt * 10.0;
    p.pos = p.pos + p.vel * dt;

    // Apply wrap-around to actual position
    if (p.pos.x > params.aspect_ratio) { p.pos.x -= 2.0 * params.aspect_ratio; }
    else if (p.pos.x < -params.aspect_ratio) { p.pos.x += 2.0 * params.aspect_ratio; }
    
    if (p.pos.y > 1.0) { p.pos.y -= 2.0; }
    else if (p.pos.y < -1.0) { p.pos.y += 2.0; }

    particlesDst[index] = p;
}
