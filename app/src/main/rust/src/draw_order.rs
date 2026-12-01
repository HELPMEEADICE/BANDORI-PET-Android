use neocari::core::draw_order_from_raw;
use neocari::moc3::Moc3DrawableMesh;
use neocari::render::common::{DrawableInfo, draw_order_indices};

#[derive(Default)]
pub struct DrawOrder {
    keys: Vec<(i32, i32)>,
    sorted: Vec<usize>,
    pub visible: Vec<usize>,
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
        self.visible
            .extend(self.sorted.iter().copied().filter(|&index| {
                let mesh = &meshes[index];
                // is_enabled also requires nonempty vertices and indices.
                mesh.is_enabled() && mesh.opacity() > 0.0
            }));
    }
}
