struct Globals {
    resolution: vec2<f32>,
    cell_size: vec2<f32>,
    atlas_slot: vec2<f32>,
    atlas_size: vec2<f32>,
    background: vec4<f32>,
    atlas_columns: vec4<f32>,
    cursor: vec4<f32>, // physical x, y, radius, envelope
    effects: vec4<f32>, // cursor mode, audio mode, time, rms
    spectrum: vec4<f32>, // bass, mid, treble, reserved
    bands: array<vec4<f32>, 2>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var glyph_atlas: texture_2d<f32>;
@group(0) @binding(2) var glyph_sampler: sampler;

struct Cell {
    @location(0) origin: vec2<f32>,
    @location(1) glyph: u32,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, cell: Cell) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vertex_index];
    var pixel = cell.origin + corner * globals.cell_size;
    let center = cell.origin + globals.cell_size * 0.5;
    var rgb = cell.color.rgb;
    let time = globals.effects.z;
    if globals.cursor.w > 0.0 {
        let delta = center - globals.cursor.xy;
        let d = length(delta);
        let radius = globals.cursor.z;
        let r = d / radius;
        let w = (1.0 - smoothstep(0.0, 1.0, r)) * globals.cursor.w;
        let direction = delta / max(1.0, d);
        switch u32(globals.effects.x) {
            case 1u: { pixel += direction * (radius * 0.5 * w); }
            case 2u: { pixel += (pixel - globals.cursor.xy) * w; }
            case 3u: { pixel += direction * (w * 15.0 * sin(r * 19.0 - time * 10.0)); }
            case 4u: { rgb += vec3<f32>(0.35, 0.8, 0.48) * w; }
            case 5u: {
                let noise = fract(sin(dot(cell.origin, vec2<f32>(12.9898, 78.233))) * 43758.5453);
                let angle = noise * 6.283185;
                pixel += (direction + vec2<f32>(cos(angle), sin(angle))) * (radius * 0.42 * w);
                rgb = mix(rgb, globals.background.rgb, w * 0.75);
            }
            default: {}
        }
    }
    let level = globals.effects.w;
    switch u32(globals.effects.y) {
        case 1u: { rgb *= 1.0 + 1.8 * level; }
        case 2u: { rgb = mix(rgb, globals.spectrum.rgb, level * 0.85); }
        case 3u: { pixel += (pixel - globals.resolution * 0.5) * (globals.spectrum.x * 0.09); }
        case 4u: {
            let x = clamp(center.x / globals.resolution.x, 0.0, 0.99999) * 8.0;
            let i = u32(x);
            let height = globals.bands[i / 4u][i % 4u] * 0.75;
            let y = 1.0 - center.y / globals.resolution.y;
            if y < height && fract(x) < 0.93 {
                rgb += mix(vec3<f32>(0.05, 0.9, 0.35), vec3<f32>(1.0, 0.42, 0.12), y);
            }
        }
        case 5u: { pixel.y += 32.0 * level * sin(center.x * 0.012 - time * 7.0); }
        default: {}
    }
    var output: VertexOutput;
    output.position = vec4<f32>(
        pixel.x / globals.resolution.x * 2.0 - 1.0,
        1.0 - pixel.y / globals.resolution.y * 2.0,
        0.0,
        1.0,
    );
    let atlas_columns = u32(globals.atlas_columns.x);
    let atlas_col = f32(cell.glyph % atlas_columns);
    let atlas_row = f32(cell.glyph / atlas_columns);
    let atlas_origin = vec2<f32>(atlas_col * globals.atlas_slot.x, atlas_row * globals.atlas_slot.y);
    output.uv = (atlas_origin + corner * globals.atlas_slot) / globals.atlas_size;
    output.color = vec4<f32>(rgb, cell.color.a);
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let coverage = textureSample(glyph_atlas, glyph_sampler, input.uv).r;
    let rgb = input.color.rgb * coverage + globals.background.rgb * (1.0 - coverage);
    return vec4<f32>(rgb, 1.0);
}
