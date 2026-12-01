struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) mask_uv: vec2f,
    @location(2) @interpolate(flat) multiply_opacity: vec4f,
    @location(3) @interpolate(flat) screen: vec3f,
    @location(4) @interpolate(flat) mask_mode: u32,
}

@group(0) @binding(0) var color_texture: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(1) @binding(0) var mask_texture: texture_2d<f32>;

@vertex
fn vertex(
    @location(0) position: vec2f,
    @location(1) uv: vec2f,
    @location(2) multiply_opacity: vec4f,
    @location(3) screen: vec3f,
    @location(4) mask_mode: u32,
) -> VertexOutput {
    return VertexOutput(
        vec4f(position, 0.0, 1.0),
        uv,
        position * vec2f(0.5, -0.5) + 0.5,
        multiply_opacity,
        screen,
        mask_mode,
    );
}

@fragment
fn color(input: VertexOutput) -> @location(0) vec4f {
    let texel = textureSample(color_texture, linear_sampler, input.uv);
    var coverage = 1.0;
    if input.mask_mode != 0u {
        // Mask targets have exactly one mip level.
        let mask = textureSampleLevel(mask_texture, linear_sampler, input.mask_uv, 0.0).r;
        coverage = select(mask, 1.0 - mask, input.mask_mode == 2u);
    }
    let alpha = texel.a * input.multiply_opacity.a * coverage;
    let tinted = texel.rgb * input.multiply_opacity.rgb;
    let rgb = tinted + input.screen - tinted * input.screen;
    return vec4f(rgb * alpha, alpha);
}

@fragment
fn mask(input: VertexOutput) -> @location(0) vec4f {
    return vec4f(textureSample(color_texture, linear_sampler, input.uv).a);
}
