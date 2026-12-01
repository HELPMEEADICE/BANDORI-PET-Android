    #[test]
    fn compare_vulkan_fixture_pixels() {
        use crate::{framing, model::PetModel};
        use std::collections::HashMap;
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::VULKAN,
            ..InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions::default())).unwrap();
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor::default())).unwrap();
        let mut painter = Painter::new(device, queue, TextureFormat::Rgba8Unorm);
        let path = std::env::var("PROBE_MODEL").unwrap();
        let mut pet = PetModel::load(&path, HashMap::new()).unwrap();
        let mut model = UPLOAD_MODEL;
        let matrix = framing::transform(pet.bounds(), pet.flips_y(), 256, 256, (0.0, 0.0, 1.0));
        let output = std::env::var("PROBE_OUTPUT").unwrap();
        let asset = std::env::var("PROBE_ASSET").unwrap();
        for frame in 0..120 {
            if frame == 15 { pet.action(if asset == "moc2" { "[smile]" } else { "[TapBody]" }).unwrap(); }
            if frame == 30 && asset == "moc2" { pet.action("angry01.exp").unwrap(); }
            pet.look_at(0.7, 0.3);
            pet.update(1.0/60.0, (0.6,-0.2), Default::default()).unwrap();
            if matches!(frame, 0 | 15 | 30 | 60 | 89 | 119) {
                let rgba = fixture_pixels(&mut painter,[256,256],Some((&mut model,pet.meshes())),None,matrix);
                assert!(rgba.chunks_exact(4).filter(|p| p[3]>0).count()>100);
                std::fs::write(format!("{output}/vk-{asset}-{frame}.rgba"),rgba).unwrap();
            }
        }
    }
