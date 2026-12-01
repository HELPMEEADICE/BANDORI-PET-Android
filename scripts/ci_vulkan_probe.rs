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
        let path = std::path::Path::new(&path);
        let root = path.parent().unwrap();
        let mut files = HashMap::new();
        fn collect(root: &std::path::Path, dir: &std::path::Path, files: &mut HashMap<String, Vec<u8>>) {
            for item in std::fs::read_dir(dir).unwrap() {
                let p = item.unwrap().path();
                if p.is_dir() { collect(root, &p, files); } else {
                    files.insert(format!("archive://bench/{}",p.strip_prefix(root).unwrap().display()),std::fs::read(&p).unwrap());
                }
            }
        }
        collect(root, root, &mut files);
        let started = std::time::Instant::now();
        let mut pet = PetModel::load(&format!("archive://bench/{}",path.file_name().unwrap().to_str().unwrap()), files).unwrap();
        let mut model = UPLOAD_MODEL;
        painter.queue.submit([]);
        painter.device.poll(PollType::wait_indefinitely()).unwrap();
        let load_ms = started.elapsed().as_secs_f64()*1000.0;
        let target = painter.device.create_texture(&TextureDescriptor {
            label: None, size: extent([256,256]),mip_level_count:1,sample_count:1,dimension:TextureDimension::D2,
            format:TextureFormat::Rgba8Unorm,usage:TextureUsages::RENDER_ATTACHMENT,view_formats:&[],
        }).create_view(&TextureViewDescriptor::default());
        let matrix = framing::transform(pet.bounds(), pet.flips_y(), 256, 256, (0.0, 0.0, 1.0));
        let output = std::env::var("PROBE_OUTPUT").unwrap();
        let asset = std::env::var("PROBE_ASSET").unwrap();
        let mut durations = Vec::new();
        for frame in 0..120 {
            if frame == 15 { pet.action(if asset == "moc2" { "[smile]" } else { "[TapBody]" }).unwrap(); }
            if frame == 30 && asset == "moc2" { pet.action("angry01.exp").unwrap(); }
            let started = std::time::Instant::now();
            pet.look_at(0.7, 0.3);
            pet.update(1.0/60.0, (0.6,-0.2), Default::default()).unwrap();
            painter.render(&target,[256,256],Some((&mut model,pet.meshes(),matrix)),None).unwrap();
            painter.device.poll(PollType::wait_indefinitely()).unwrap();
            if frame>=10 { durations.push(started.elapsed().as_secs_f64()*1000.0); }
            if matches!(frame, 0 | 15 | 30 | 60 | 89 | 119) {
                let rgba = fixture_pixels(&mut painter,[256,256],Some((&mut model,pet.meshes())),None,matrix);
                assert!(rgba.chunks_exact(4).filter(|p| p[3]>0).count()>100);
                std::fs::write(format!("{output}/vk-{asset}-{frame}.rgba"),rgba).unwrap();
            }
        }
        durations.sort_by(f64::total_cmp);
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak = status.lines().find(|s| s.starts_with("VmHWM:")).unwrap().split_whitespace().nth(1).unwrap();
        println!("METRICS {asset} {load_ms:.2} {:.3} {peak}", durations[durations.len()/2]);
    }
