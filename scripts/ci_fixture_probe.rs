    #[test]
    fn compare_fixture_performance_and_pixels() {
        use crate::{framing, model::PetModel};
        use std::{collections::HashMap, path::Path, time::Instant};
        #[link(name = "GLESv2")]
        unsafe extern "C" { fn glFinish(); }
        fn collect(dir: &Path, root: &Path, files: &mut HashMap<String, Vec<u8>>) {
            for item in std::fs::read_dir(dir).unwrap() {
                let path = item.unwrap().path();
                if path.is_dir() {
                    collect(&path, root, files);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                    files.insert(format!("archive://bench/{name}"), std::fs::read(path).unwrap());
                }
            }
        }
        fn stage(label: &str) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let kb = |key: &str| status.lines().find(|line| line.starts_with(key)).unwrap().split_whitespace().nth(1).unwrap();
            println!("STAGE {label} {} {}", kb("VmRSS:"), kb("VmHWM:"));
        }
        let _context = Context::new();
        let path = std::env::var("PROBE_MODEL").unwrap();
        let path = Path::new(&path);
        let root = path.parent().unwrap();
        let mut files = HashMap::new();
        collect(root, root, &mut files);
        let model_path = format!("archive://bench/{}", path.file_name().unwrap().to_str().unwrap());
        stage("archive-ready");
        let started = Instant::now();
        let mut pet = PetModel::load(&model_path, files).unwrap();
        stage("model-loaded");
        let mut renderer = UPLOAD_MODEL;
        unsafe { glFinish(); }
        let load_ms = started.elapsed().as_secs_f64() * 1000.0;
        stage("uploaded");
        let size = 256;
        let matrix = framing::transform(pet.bounds(), pet.flips_y(), size, size, (0.0, 0.0, 1.0));
        let output = std::env::var("PROBE_OUTPUT").unwrap();
        let asset = std::env::var("PROBE_ASSET").unwrap();
        let mut durations = Vec::new();
        for frame in 0..120 {
            if frame == 15 {
                pet.action(if asset == "moc2" { "[smile]" } else { "[TapBody]" }).unwrap();
            }
            if frame == 30 && asset == "moc2" {
                pet.action("angry01.exp").unwrap();
            }
            let started = Instant::now();
            pet.look_at(0.7, 0.3);
            pet.update(1.0 / 60.0, (0.6, -0.2), Default::default()).unwrap();
            unsafe {
                ffi::glViewport(0, 0, size, size);
                ffi::glClearColor(0.0, 0.0, 0.0, 0.0);
                ffi::glClear(ffi::GL_COLOR_BUFFER_BIT);
            }
            renderer.draw(pet.meshes(), matrix, size, size).unwrap();
            unsafe { glFinish(); }
            if matches!(frame,0|119) { stage(if frame==0 {"first-frame"} else {"last-frame"}); }
            if frame >= 10 {
                durations.push(started.elapsed().as_secs_f64() * 1000.0);
            }
            if matches!(frame, 0 | 15 | 30 | 60 | 89 | 119) {
                let mut rgba = vec![0u8; (size * size * 4) as usize];
                unsafe { glReadPixels(0,0,size,size,ffi::GL_RGBA,ffi::GL_UNSIGNED_BYTE,rgba.as_mut_ptr().cast()); }
                assert!(rgba.chunks_exact(4).filter(|px| px[3] > 0).count() > 100);
                std::fs::write(format!("{output}/{asset}-{frame}.rgba"), rgba).unwrap();
            }
        }
        durations.sort_by(f64::total_cmp);
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak = status.lines().find(|s| s.starts_with("VmHWM:")).unwrap().split_whitespace().nth(1).unwrap();
        println!("METRICS {asset} {load_ms:.2} {:.3} {peak}", durations[durations.len()/2]);
    }
    #[test]
    fn compare_rgb_atlas_decode() {
        use std::io::BufReader;

        let path = std::env::var("PROBE_RGB_ATLAS").unwrap();
        let start = std::time::Instant::now();
        let file = std::fs::File::open(&path).unwrap();
        let texture = UploadTexture::png(path, BufReader::new(file)).unwrap();
        let mut bytes = 0;
        let mut max_chunk = 0;
        texture.write_strips(|_, _, rgba| {
            bytes += rgba.len();
            max_chunk = max_chunk.max(rgba.len());
            std::hint::black_box(rgba);
            Ok(())
        }).unwrap();
        assert_eq!(bytes, 16 * 1024 * 1024);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak = status.lines().find(|s| s.starts_with("VmHWM:")).unwrap().split_whitespace().nth(1).unwrap();
        println!("ATLAS_METRICS {ms:.2} {max_chunk} {peak}");
    }
