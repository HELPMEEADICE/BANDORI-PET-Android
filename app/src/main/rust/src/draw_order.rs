use neocari::core::draw_order_from_raw;
use neocari::moc3::Moc3DrawableMesh;
use neocari::render::common::{DrawableInfo, draw_order_indices};

#[derive(Default)]
pub struct DrawOrder {
    keys: Vec<(i32, i32)>,
    sorted: Vec<usize>,
    pub visible: Vec<usize>,
    pub needed: Vec<bool>,
}

impl DrawOrder {
    pub fn update(&mut self, meshes: &[Moc3DrawableMesh]) {
        let keys = meshes
            .iter()
            .map(|mesh| (draw_order_from_raw(mesh.draw_order()), mesh.render_order()));
        if !self.keys.iter().copied().eq(keys.clone()) {
            self.keys.clear();
            self.keys.extend(keys);
            // Let Neocari resolve both MOC2 draw order and MOC3 render ranks.
            // Its full clipping metadata is only needed here when the order changes.
            let infos: Vec<_> = meshes.iter().map(DrawableInfo::from_mesh).collect();
            self.sorted = draw_order_indices(&infos);
        }
        self.visible.clear();
        self.needed.resize(meshes.len(), false);
        self.needed.fill(false);
        for &index in &self.sorted {
            let mesh = &meshes[index];
            // Mask sources can contribute even if hidden in the color pass.
            if mesh.is_enabled() && mesh.opacity() > 0.0 {
                self.visible.push(index);
                self.needed[index] = true;
                for &mask in mesh.masks() {
                    if let Some(needed) = self.needed.get_mut(mask as usize) {
                        *needed = true;
                    }
                }
            }
        }
    }
}
