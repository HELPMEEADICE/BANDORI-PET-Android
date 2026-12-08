//! Live2D compositing and overlays shared by Android Vulkan and offscreen tests.
use std::mem::size_of;
use std::ops::Range;

use bytemuck::{Pod, Zeroable, cast_slice};
use neocari::moc3::{Moc3DrawableBlendMode, Moc3DrawableMesh};
use wgpu::util::DeviceExt;
use wgpu::*;

use crate::draw_order::DrawOrder;
use crate::overlays::{background_vertices, fps_vertices};
use crate::texture::UploadTexture;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Material {
    multiply: [f32; 3],
    opacity: f32,
    screen: [f32; 3],
    mask_mode: u32,
}

impl Material {
    const WHITE: Self = Self {
        multiply: [1.0; 3],
        opacity: 1.0,
        screen: [0.0; 3],
        mask_mode: 0,
    };
}

struct Image {
    view: TextureView,
    binding: BindGroup,
}

struct Overlay {
    vertices: Buffer,
    count: u32,
}

struct Mesh {
    indices: Range<u32>,
    base_vertex: i32,
    vertex_count: usize,
    texture: usize,
}

pub struct Model {
    textures: Vec<Image>,
    meshes: Vec<Mesh>,
    indices: Buffer,
    positions: Buffer,
    uvs: Buffer,
    materials: Buffer,
    position_data: Vec<[f32; 2]>,
    material_data: Vec<Material>,
    order: DrawOrder,
    mask: Option<([u32; 2], Image)>,
}

pub struct Painter {
    pub device: Device,
    pub queue: Queue,
    texture_layout: BindGroupLayout,
    sampler: Sampler,
    white: Image,
    pipelines: [RenderPipeline; 4],
    mask_pipeline: RenderPipeline,
    overlay_materials: Buffer,
    background: Option<([i32; 2], Image)>,
    background_mesh: Option<([u32; 2], Overlay)>,
    fps_mesh: Option<(([u32; 2], i32), Overlay)>,
}

impl Painter {
    pub fn new(device: Device, queue: Queue, format: TextureFormat) -> Self {
        let texture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Live2D texture"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let white = create_image(
            &device,
            &texture_layout,
            &sampler,
            [1, 1],
            TextureFormat::Rgba8Unorm,
            TextureUsages::COPY_DST,
        );
        write_image(&queue, &white, 0, [1, 1], &[255; 4]);
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Live2D pipeline layout"),
            bind_group_layouts: &[Some(&texture_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Live2D"),
            source: ShaderSource::Wgsl(include_str!("live2d.wgsl").into()),
        });
        let pipeline = |entry, format, blend| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(VertexBufferLayout {
                            array_stride: size_of::<[f32; 2]>() as u64,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &vertex_attr_array![0 => Float32x2],
                        }),
                        Some(VertexBufferLayout {
                            array_stride: size_of::<[f32; 2]>() as u64,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &vertex_attr_array![1 => Float32x2],
                        }),
                        Some(VertexBufferLayout {
                            array_stride: size_of::<Material>() as u64,
                            step_mode: VertexStepMode::Instance,
                            attributes: &vertex_attr_array![2 => Float32x4, 3 => Float32x3, 4 => Uint32],
                        }),
                    ],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let normal = BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let pipelines = [
            normal,
            preserve_alpha(BlendFactor::One, BlendFactor::One),
            preserve_alpha(BlendFactor::Dst, BlendFactor::OneMinusSrcAlpha),
            preserve_alpha(BlendFactor::One, BlendFactor::OneMinusSrc),
        ]
        .map(|blend| pipeline("color", format, blend));
        // Every channel of the mask shader contains the same 8-bit coverage.
        let mask_pipeline = pipeline(
            "mask",
            TextureFormat::R8Unorm,
            preserve_alpha(BlendFactor::One, BlendFactor::OneMinusSrc),
        );
        let overlay_materials = buffer(
            &device,
            "Overlay materials",
            &[
                Material::WHITE,
                Material {
                    multiply: [0.0; 3],
                    opacity: 0.8,
                    ..Material::WHITE
                },
                Material {
                    opacity: 0.95,
                    ..Material::WHITE
                },
            ],
            BufferUsages::VERTEX,
        );
        Self {
            device,
            queue,
            texture_layout,
            sampler,
            white,
            pipelines,
            mask_pipeline,
            overlay_materials,
            background: None,
            background_mesh: None,
            fps_mesh: None,
        }
    }

    pub fn set_background(
        &mut self,
        pixels: &[u32],
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        self.background = None;
        self.background_mesh = None;
        if pixels.is_empty() || width <= 0 || height <= 0 {
            return Ok(());
        }
        let size = [width as u32, height as u32];
        if pixels.len() != width as usize * height as usize {
            return Err("背景像素数量与尺寸不匹配".into());
        }
        // Android's ARGB ints are BGRA bytes on our little-endian targets.
        let image = self.texture_for_upload(size, TextureFormat::Bgra8Unorm)?;
        write_image(&self.queue, &image, 0, size, cast_slice(pixels));
        self.background = Some(([width, height], image));
        Ok(())
    }

    fn texture_for_upload(&self, size: [u32; 2], format: TextureFormat) -> Result<Image, String> {
        let [width, height] = size;
        let limit = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > limit || height > limit {
            return Err(format!("Vulkan 贴图尺寸 {width}×{height} 超出设备限制"));
        }
        Ok(create_image(
            &self.device,
            &self.texture_layout,
            &self.sampler,
            size,
            format,
            TextureUsages::COPY_DST,
        ))
    }

    pub fn load_model(
        &self,
        textures: impl ExactSizeIterator<Item = Result<UploadTexture, String>>,
        meshes: &[Moc3DrawableMesh],
    ) -> Result<Model, String> {
        let mut uvs = Vec::<[f32; 2]>::new();
        let mut indices = Vec::new();
        let mut ranges = Vec::with_capacity(meshes.len());
        for mesh in meshes {
            let texture = mesh.texture_index() as usize;
            if texture >= textures.len() {
                return Err(format!(
                    "模型网格引用了不存在的贴图 {}",
                    mesh.texture_index()
                ));
            }
            if mesh
                .indices()
                .iter()
                .any(|&index| index as usize >= mesh.vertices().len())
            {
                return Err("模型网格包含越界顶点索引".into());
            }
            let start = indices.len() as u32;
            indices.extend_from_slice(mesh.indices());
            ranges.push(Mesh {
                indices: start..indices.len() as u32,
                base_vertex: uvs.len() as i32,
                vertex_count: mesh.vertices().len(),
                texture,
            });
            uvs.extend(mesh.vertices().iter().map(|vertex| vertex.uv()));
        }
        let vertex_count = uvs.len();
        let position_bytes = vertex_count.max(1) * size_of::<[f32; 2]>();
        let material_bytes = (meshes.len() + 1) * size_of::<Material>();
        let index_bytes = indices.len().max(2).next_multiple_of(2) * size_of::<u16>();
        if [position_bytes, material_bytes, index_bytes]
            .into_iter()
            .any(|bytes| bytes as u64 > self.device.limits().max_buffer_size)
        {
            return Err("模型网格超过设备 Vulkan 缓冲区限制".into());
        }
        let textures = textures
            .map(|texture| {
                let texture = texture?;
                let width = texture.width();
                let height = texture.height();
                let image = self.texture_for_upload([width, height], TextureFormat::Rgba8Unorm)?;
                let mut staged_bytes = 0;
                let upload = texture.write_strips(|y, rows, rgba| {
                    write_image(&self.queue, &image, y, [width, rows], rgba);
                    staged_bytes += rgba.len();
                    // Start transferring large atlases while the next rows decode.
                    if staged_bytes >= 2 * 1024 * 1024 {
                        self.queue.submit([]);
                        staged_bytes = 0;
                    }
                    Ok(())
                });
                // Flush partial uploads too, so a decoder error leaves no pending
                // staging buffers waiting for an unrelated frame submission.
                if staged_bytes != 0 {
                    self.queue.submit([]);
                }
                upload?;
                Ok(image)
            })
            .collect::<Result<_, String>>()?;
        let writable_buffer = |label, bytes| {
            self.device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: bytes as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        if indices.is_empty() {
            indices.push(0);
        }
        if uvs.is_empty() {
            uvs.push([0.0; 2]);
        }
        let mut material_data = vec![Material::zeroed(); meshes.len()];
        material_data.push(Material::WHITE);
        Ok(Model {
            textures,
            meshes: ranges,
            indices: buffer(&self.device, "Model indices", &indices, BufferUsages::INDEX),
            positions: writable_buffer("Model positions", position_bytes),
            uvs: buffer(&self.device, "Model UVs", &uvs, BufferUsages::VERTEX),
            materials: buffer(
                &self.device,
                "Model materials",
                &material_data,
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            ),
            position_data: vec![[0.0; 2]; vertex_count],
            material_data,
            order: DrawOrder::default(),
            mask: None,
        })
    }

    pub fn render(
        &mut self,
        view: &TextureView,
        size: [u32; 2],
        model: Option<(&mut Model, &[Moc3DrawableMesh], [f32; 4])>,
        fps: Option<i32>,
    ) -> Result<(), String> {
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor::default());
        self.prepare_overlays(size, fps);
        let model = if let Some((model, meshes, transform)) = model {
            model.order.update(meshes);
            model.update(&self.queue, meshes, transform)?;
            (!model.order.visible.is_empty()).then_some((model, meshes))
        } else {
            None
        };
        if let Some((model, meshes)) = model {
            self.draw_model(&mut encoder, view, size, model, meshes, fps.is_some());
        } else {
            let mut pass = begin_pass(&mut encoder, view, LoadOp::Clear(Color::TRANSPARENT));
            self.draw_background(&mut pass);
            self.draw_fps(&mut pass, fps.is_some());
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    fn prepare_overlays(&mut self, size: [u32; 2], fps: Option<i32>) {
        let [width, height] = size.map(|value| value as i32);
        if let Some(([image_width, image_height], _)) = &self.background
            && self
                .background_mesh
                .as_ref()
                .is_none_or(|(key, _)| *key != size)
        {
            let corners = background_vertices(width, height, *image_width, *image_height);
            let vertices = [0, 1, 2, 2, 1, 3].map(|corner| {
                let start = corner * 4;
                Vertex {
                    position: [corners[start], corners[start + 1]],
                    uv: [corners[start + 2], corners[start + 3]],
                }
            });
            self.background_mesh = Some((size, Overlay::new(&self.device, &vertices)));
        }
        if let Some(fps) = fps
            && self
                .fps_mesh
                .as_ref()
                .is_none_or(|(key, _)| *key != (size, fps))
        {
            let points = fps_vertices(fps, width, height);
            let vertices: Vec<_> = [(3.0 / width as f32, -3.0 / height as f32), (0.0, 0.0)]
                .into_iter()
                .flat_map(|(dx, dy)| {
                    points.as_chunks::<2>().0.iter().map(move |xy| Vertex {
                        position: [xy[0] + dx, xy[1] + dy],
                        uv: [0.0; 2],
                    })
                })
                .collect();
            self.fps_mesh = Some(((size, fps), Overlay::new(&self.device, &vertices)));
        }
    }

    fn draw_overlay(
        &self,
        pass: &mut RenderPass<'_>,
        mesh: &Overlay,
        image: &Image,
        materials: Range<u32>,
    ) {
        pass.set_pipeline(&self.pipelines[0]);
        pass.set_bind_group(0, &image.binding, &[]);
        pass.set_bind_group(1, &self.white.binding, &[]);
        let uv_offset = mesh.count as u64 * size_of::<[f32; 2]>() as u64;
        pass.set_vertex_buffer(0, mesh.vertices.slice(..uv_offset));
        pass.set_vertex_buffer(1, mesh.vertices.slice(uv_offset..));
        pass.set_vertex_buffer(2, self.overlay_materials.slice(..));
        let count = mesh.count / materials.len() as u32;
        for (index, material) in materials.enumerate() {
            let start = index as u32 * count;
            pass.draw(start..start + count, material..material + 1);
        }
    }

    fn draw_background(&self, pass: &mut RenderPass<'_>) {
        if let (Some((_, image)), Some((_, mesh))) = (&self.background, &self.background_mesh) {
            self.draw_overlay(pass, mesh, image, 0..1);
        }
    }

    fn draw_fps(&self, pass: &mut RenderPass<'_>, enabled: bool) {
        if enabled && let Some((_, mesh)) = &self.fps_mesh {
            self.draw_overlay(pass, mesh, &self.white, 1..3);
        }
    }

    fn draw_model(
        &self,
        encoder: &mut CommandEncoder,
        view: &TextureView,
        size: [u32; 2],
        model: &mut Model,
        meshes: &[Moc3DrawableMesh],
        show_fps: bool,
    ) {
        let mut remaining = model.order.visible.as_slice();
        let mut first_color_pass = true;
        // Leading unmasked meshes can share the first masked color pass. This
        // preserves draw order without an extra surface store/load on tiled GPUs.
        let mut masks = remaining
            .iter()
            .map(|&index| meshes[index].masks())
            .find(|masks| !masks.is_empty())
            .unwrap_or_default();
        while !remaining.is_empty() {
            let end = remaining
                .iter()
                .position(|&i| !meshes[i].masks().is_empty() && meshes[i].masks() != masks)
                .unwrap_or(remaining.len());
            let (group, rest) = remaining.split_at(end);
            remaining = rest;
            let mask = if masks.is_empty() {
                &self.white
            } else {
                // The same target is reusable for any number of distinct mask sets.
                self.ensure_mask(&mut model.mask, size);
                let (_, mask) = model.mask.as_ref().expect("mask was just allocated");
                let mut pass = begin_pass(encoder, &mask.view, LoadOp::Clear(Color::TRANSPARENT));
                pass.set_pipeline(&self.mask_pipeline);
                pass.set_bind_group(1, &self.white.binding, &[]);
                model.bind(&mut pass);
                for &mask_index in masks {
                    if let Some(mask_mesh) = model.meshes.get(mask_index as usize) {
                        model.draw(&mut pass, mask_mesh, model.meshes.len() as u32);
                    }
                }
                mask
            };
            // Keep the background and FPS in the first and last color passes so a
            // tile-based GPU needn't store/load the surface just for an overlay.
            let load = if first_color_pass {
                LoadOp::Clear(Color::TRANSPARENT)
            } else {
                LoadOp::Load
            };
            let mut pass = begin_pass(encoder, view, load);
            if first_color_pass {
                self.draw_background(&mut pass);
                first_color_pass = false;
            }
            model.bind(&mut pass);
            pass.set_bind_group(1, &mask.binding, &[]);
            for &index in group {
                let pipeline = match meshes[index].blend_mode() {
                    Moc3DrawableBlendMode::Normal => 0,
                    Moc3DrawableBlendMode::Additive => 1,
                    Moc3DrawableBlendMode::Multiplicative => 2,
                    Moc3DrawableBlendMode::Screen => 3,
                };
                pass.set_pipeline(&self.pipelines[pipeline]);
                model.draw(&mut pass, &model.meshes[index], index as u32);
            }
            if remaining.is_empty() {
                self.draw_fps(&mut pass, show_fps);
            }
            masks = remaining
                .first()
                .map_or(&[], |&index| meshes[index].masks());
        }
    }

    fn ensure_mask(&self, mask: &mut Option<([u32; 2], Image)>, size: [u32; 2]) {
        let limit = self.device.limits().max_texture_dimension_2d.min(2048);
        let scale = (limit as f32 / size[0].max(size[1]) as f32).min(1.0);
        let size = size.map(|dimension| ((dimension as f32 * scale) as u32).max(1));
        if mask
            .as_ref()
            .is_none_or(|(allocated, _)| *allocated != size)
        {
            *mask = Some((
                size,
                create_image(
                    &self.device,
                    &self.texture_layout,
                    &self.sampler,
                    size,
                    TextureFormat::R8Unorm,
                    TextureUsages::RENDER_ATTACHMENT,
                ),
            ));
        }
    }
}

impl Model {
    fn update(
        &mut self,
        queue: &Queue,
        meshes: &[Moc3DrawableMesh],
        transform: [f32; 4],
    ) -> Result<(), String> {
        let [sx, sy, tx, ty] = transform;
        if meshes.len() != self.meshes.len() {
            return Err("动画更新改变了 Vulkan 模型网格的拓扑".into());
        }
        if meshes
            .iter()
            .zip(&self.meshes)
            .any(|(mesh, range)| mesh.vertices().len() != range.vertex_count)
        {
            return Err("动画更新改变了 Vulkan 模型网格的拓扑".into());
        }
        let mut positions = self.position_data.len()..0;
        let mut materials = meshes.len()..0;
        for (index, (mesh, range)) in meshes.iter().zip(&self.meshes).enumerate() {
            if self.order.needed[index] && range.vertex_count > 0 {
                let start = range.base_vertex as usize;
                let end = start + range.vertex_count;
                for (position, vertex) in self.position_data[start..end]
                    .iter_mut()
                    .zip(mesh.vertices())
                {
                    let [x, y] = vertex.position();
                    *position = [x * sx + tx, y * sy + ty];
                }
                positions.start = positions.start.min(start);
                positions.end = end;
            }
        }
        for &index in &self.order.visible {
            let mesh = &meshes[index];
            let material = Material {
                multiply: mesh.multiply_color(),
                opacity: mesh.opacity(),
                screen: mesh.screen_color(),
                mask_mode: if mesh.masks().is_empty() {
                    0
                } else if mesh.is_inverted_mask() {
                    2
                } else {
                    1
                },
            };
            if bytemuck::bytes_of(&self.material_data[index]) != bytemuck::bytes_of(&material) {
                self.material_data[index] = material;
                materials.start = materials.start.min(index);
                materials.end = materials.end.max(index + 1);
            }
        }
        if !positions.is_empty() {
            queue.write_buffer(
                &self.positions,
                (positions.start * size_of::<[f32; 2]>()) as u64,
                cast_slice(&self.position_data[positions]),
            );
        }
        if !materials.is_empty() {
            queue.write_buffer(
                &self.materials,
                (materials.start * size_of::<Material>()) as u64,
                cast_slice(&self.material_data[materials]),
            );
        }
        Ok(())
    }

    fn bind(&self, pass: &mut RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.positions.slice(..));
        pass.set_vertex_buffer(1, self.uvs.slice(..));
        pass.set_vertex_buffer(2, self.materials.slice(..));
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
    }

    fn draw(&self, pass: &mut RenderPass<'_>, mesh: &Mesh, material: u32) {
        if !mesh.indices.is_empty() {
            pass.set_bind_group(0, &self.textures[mesh.texture].binding, &[]);
            pass.draw_indexed(
                mesh.indices.clone(),
                mesh.base_vertex,
                material..material + 1,
            );
        }
    }
}

impl Overlay {
    fn new(device: &Device, vertices: &[Vertex]) -> Self {
        let data: Vec<_> = vertices
            .iter()
            .map(|vertex| vertex.position)
            .chain(vertices.iter().map(|vertex| vertex.uv))
            .collect();
        Self {
            vertices: buffer(device, "Overlay vertices", &data, BufferUsages::VERTEX),
            count: vertices.len() as u32,
        }
    }
}

fn preserve_alpha(src_factor: BlendFactor, dst_factor: BlendFactor) -> BlendState {
    BlendState {
        color: BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::Zero,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
    }
}

fn buffer<T: Pod>(device: &Device, label: &str, values: &[T], usage: BufferUsages) -> Buffer {
    device.create_buffer_init(&util::BufferInitDescriptor {
        label: Some(label),
        contents: cast_slice(values),
        usage,
    })
}

fn extent([width, height]: [u32; 2]) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn create_image(
    device: &Device,
    layout: &BindGroupLayout,
    sampler: &Sampler,
    size: [u32; 2],
    format: TextureFormat,
    usage: TextureUsages,
) -> Image {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("Live2D image"),
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING | usage,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    let binding = device.create_bind_group(&BindGroupDescriptor {
        label: Some("Live2D texture binding"),
        layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::Sampler(sampler),
            },
        ],
    });
    Image { view, binding }
}

fn write_image(queue: &Queue, image: &Image, y: u32, size: [u32; 2], pixels: &[u8]) {
    let mut target = image.view.texture().as_image_copy();
    target.origin.y = y;
    queue.write_texture(
        target,
        pixels,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: None,
        },
        extent(size),
    );
}

fn begin_pass<'a>(
    encoder: &'a mut CommandEncoder,
    view: &TextureView,
    load: LoadOp<Color>,
) -> RenderPass<'a> {
    encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("Live2D render pass"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load,
                store: StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::gles::tests::{near, quad, striped_texture};
    use neocari::assets::DecodedTexture;

    fn render_pixels(
        painter: &mut Painter,
        size: [u32; 2],
        model: Option<(&mut Model, &[Moc3DrawableMesh])>,
        fps: Option<i32>,
    ) -> Vec<u8> {
        let texture = painter.device.create_texture(&TextureDescriptor {
            label: None,
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        painter
            .render(
                &texture.create_view(&TextureViewDescriptor::default()),
                size,
                model.map(|(gpu, meshes)| (gpu, meshes, [1.0, 1.0, 0.0, 0.0])),
                fps,
            )
            .unwrap();
        let [width, height] = size;
        let stride = (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = painter.device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(stride * height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = painter
            .device
            .create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &readback,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            extent(size),
        );
        painter.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        let slice = readback.slice(..);
        slice.map_async(MapMode::Read, move |result| sender.send(result).unwrap());
        painter.device.poll(PollType::wait_indefinitely()).unwrap();
        receiver.recv().unwrap().unwrap();
        slice
            .get_mapped_range()
            .unwrap()
            .chunks_exact(stride as usize)
            .flat_map(|row| row[..(width * 4) as usize].iter().copied())
            .collect()
    }

    fn pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let offset = (y * width + x) * 4;
        rgba[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    #[ignore = "requires a Vulkan driver; exercised with Mesa by GitHub Actions"]
    fn vulkan_pixels_cover_blends_order_soft_masks_resize_and_overlays() {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::VULKAN,
            ..InstanceDescriptor::new_without_display_handle()
        });
        let adapter =
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions::default()))
                .unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let mut painter = Painter::new(device, queue, TextureFormat::Rgba8Unorm);
        for (flags, background, expected) in [
            (0, false, [128, 0, 0, 128]),
            (0, true, [128, 0, 127, 255]),
            (1, true, [128, 0, 255, 255]),
            (2, true, [0, 0, 127, 255]),
            (4, true, [128, 0, 255, 255]),
        ] {
            let pixels = if background { &[0xff0000ff][..] } else { &[] };
            painter.set_background(pixels, 1, 1).unwrap();
            let meshes = [quad(0, flags, 1.0, 0.0, vec![])];
            let texture = DecodedTexture::new(1, 1, vec![255, 0, 0, 128]);
            let mut model = painter
                .load_model(std::iter::once(Ok(texture.into())), &meshes)
                .unwrap();
            let rgba = render_pixels(&mut painter, [64, 64], Some((&mut model, &meshes)), None);
            near(pixel(&rgba, 64, 32, 32), expected);
        }
        painter.set_background(&[], 0, 0).unwrap();
        let meshes = [
            quad(0, 0, 0.0, 0.0, vec![]),
            quad(1, 8, 1.0, 2.0, vec![0]),
            quad(2, 0, 1.0, 1.0, vec![0]),
        ];
        let mut model = painter
            .load_model(
                [
                    DecodedTexture::new(2, 1, vec![255, 255, 255, 0, 255, 255, 255, 255]),
                    DecodedTexture::new(1, 1, vec![255, 0, 0, 255]),
                    DecodedTexture::new(1, 1, vec![0, 255, 0, 255]),
                ]
                .into_iter()
                .map(|texture| Ok(texture.into())),
                &meshes,
            )
            .unwrap();
        for width in [64, 32] {
            let rgba = render_pixels(&mut painter, [width, 64], Some((&mut model, &meshes)), None);
            let width = width as usize;
            near(pixel(&rgba, width, width / 8, 32), [255, 0, 0, 255]);
            near(pixel(&rgba, width, 7 * width / 8, 32), [0, 255, 0, 255]);
            let center = pixel(&rgba, width, width / 2, 32);
            assert!(
                center[0] > 100 && center[0] < 160 && center[1] > 40,
                "{center:?}"
            );
        }
        // Two half-opaque mask sources compose to 3/4 coverage in R8.
        let meshes = [
            quad(0, 0, 0.0, 0.0, vec![]),
            quad(0, 0, 0.0, 1.0, vec![]),
            quad(1, 0, 1.0, 2.0, vec![0, 1]),
        ];
        let mut model = painter
            .load_model(
                [
                    DecodedTexture::new(1, 1, vec![255, 255, 255, 128]),
                    DecodedTexture::new(1, 1, vec![255, 0, 0, 255]),
                ]
                .into_iter()
                .map(|texture| Ok(texture.into())),
                &meshes,
            )
            .unwrap();
        let rgba = render_pixels(&mut painter, [64, 64], Some((&mut model, &meshes)), None);
        near(pixel(&rgba, 64, 32, 32), [192, 0, 0, 192]);

        // A hidden mask source must be uploaded when its consumer becomes
        // visible. A leading unmasked mesh still blends underneath that consumer.
        let mut meshes = [
            quad(0, 0, 0.0, 0.0, vec![]),
            quad(1, 0, 1.0, 1.0, vec![]),
            quad(2, 0, 0.0, 2.0, vec![0]),
        ];
        let mut model = painter
            .load_model(
                [
                    DecodedTexture::new(1, 1, vec![255, 255, 255, 128]),
                    DecodedTexture::new(1, 1, vec![0, 0, 255, 255]),
                    DecodedTexture::new(1, 1, vec![255, 0, 0, 255]),
                ]
                .into_iter()
                .map(|texture| Ok(texture.into())),
                &meshes,
            )
            .unwrap();
        for (opacity, expected) in [
            (0.0, [0, 0, 255, 255]),
            (1.0, [128, 0, 127, 255]),
            (0.5, [64, 0, 191, 255]),
            (0.5, [64, 0, 191, 255]),
        ] {
            meshes[2] = quad(2, 0, opacity, 2.0, vec![0]);
            let rgba = render_pixels(&mut painter, [64, 64], Some((&mut model, &meshes)), None);
            near(pixel(&rgba, 64, 32, 32), expected);
        }

        let meshes = [quad(0, 0, 1.0, 0.0, vec![])];
        let mut model = painter
            .load_model(std::iter::once(Ok(striped_texture())), &meshes)
            .unwrap();
        let rgba = render_pixels(&mut painter, [64, 64], Some((&mut model, &meshes)), None);
        near(pixel(&rgba, 64, 32, 55), [255, 0, 0, 255]);
        near(pixel(&rgba, 64, 32, 31), [0, 255, 0, 255]);
        near(pixel(&rgba, 64, 32, 3), [0, 0, 255, 255]);
        painter
            .set_background(&[0xffff0000, 0xff0000ff], 1, 2)
            .unwrap();
        let rgba = render_pixels(&mut painter, [64, 128], None, Some(60));
        near(pixel(&rgba, 64, 63, 0), [255, 0, 0, 255]);
        near(pixel(&rgba, 64, 63, 127), [0, 0, 255, 255]);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[1] > 200));
    }
}
