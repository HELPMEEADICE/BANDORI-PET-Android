import os
import pathlib
import subprocess
import shutil
import json
import sys
import statistics

here = pathlib.Path.cwd()
tmp = pathlib.Path(os.environ["RUNNER_TEMP"])
target = tmp / "probe-target"
os.environ.update(CARGO_TARGET_DIR=str(target), EGL_PLATFORM="surfaceless", LIBGL_ALWAYS_SOFTWARE="true", LP_NUM_THREADS="2")
model2 = tmp / "kasumi2"
subprocess.run([sys.executable, "scripts/fetch_render_fixture.py", model2], check=True)
probe = (here / "scripts/ci_fixture_probe.rs").read_text()
binaries = {}
runs = {}
for version in ("base","head"):
    repo = here / version
    cargo = repo / "app/src/main/rust/Cargo.toml"
    if version == "base":
        subprocess.run(["cargo","update","--manifest-path",cargo,"--package","neocari"], check=True)
        metadata = json.loads(subprocess.check_output(["cargo","metadata","--manifest-path",cargo,"--locked","--format-version","1"]))
        model3 = next(pathlib.Path(p["manifest_path"]).parent for p in metadata["packages"] if p["name"]=="neocari") / "assets/models/Hiyori/Hiyori.model3.json"
    else:
        shutil.copy(here/"base/app/src/main/rust/Cargo.lock",cargo.with_name("Cargo.lock"))
    gp = cargo.parent / "src/gles.rs"
    source = gp.read_text().rstrip()
    assert source.endswith("}") and "[0x3057, 64, 0x3056, 64," in source
    source = source.replace("[0x3057, 64, 0x3056, 64,", "[0x3057, 256, 0x3056, 256,")
    expr = "{ let (textures, meshes) = pet.prepare_upload(); ModelRenderer::new(textures, meshes).unwrap() }" if version == "head" else "ModelRenderer::new(pet.take_textures(), pet.meshes()).unwrap()"
    gp.write_text(source[:-1] + probe.replace("UPLOAD_MODEL", expr) + "\n}\n")
    cmd = ["cargo","test","--manifest-path",cargo,"--release","--locked","--no-run","--message-format=json-render-diagnostics"]
    records = [json.loads(line) for line in subprocess.check_output(cmd,text=True).splitlines()]
    exe = next(r["executable"] for r in records if r.get("executable") and r["target"]["name"]=="bandoripet")
    binaries[version] = tmp / f"probe-{version}"
    shutil.copy2(exe,binaries[version])
    runs[version] = {"moc2":[], "moc3":[]}
for i in range(5):
    for version in (("base","head") if i%2==0 else ("head","base")):
        for asset,model in (("moc2",model2/"kasumi2.model.json"),("moc3",model3)):
            out = tmp/f"pixels-{version}-{i}"
            out.mkdir(exist_ok=True)
            env = {**os.environ,"PROBE_MODEL":str(model),"PROBE_OUTPUT":str(out),"PROBE_ASSET":asset}
            logs = subprocess.check_output([binaries[version],"--exact","gles::tests::compare_fixture_performance_and_pixels","--nocapture"],env=env,text=True)
            metrics = next(line.split() for line in logs.splitlines() if line.startswith("METRICS "))
            runs[version][asset].append(list(map(float, metrics[2:])))
    base_pixels = tmp/f"pixels-base-{i}"
    head_pixels = tmp/f"pixels-head-{i}"
    files = sorted(p.name for p in base_pixels.glob("*.rgba"))
    assert len(files)==12 and files==sorted(p.name for p in head_pixels.glob("*.rgba"))
    for name in files:
        a,b=(base_pixels/name).read_bytes(),(head_pixels/name).read_bytes()
        assert a==b, f"{name}: {sum(x!=y for x,y in zip(a,b))} RGBA bytes differ"
print("All 12 full RGBA frames match in each of 5 runs.")
rows = ["|Model|Version|Load and upload (ms)|Median animated frame (ms)|Peak process RSS (MiB)|","|---|---|---:|---:|---:|"]
for asset in ("moc2","moc3"):
    for version in ("base","head"):
        timings = runs[version][asset]
        load, frame, peak = (statistics.median(x[col] for x in timings) for col in range(3))
        rows.append(f"|{asset}|{version}|{load:.2f}|{frame:.3f}|{peak/1024:.2f}|")
summary = "\n".join(rows)
print(summary)
with open(os.environ["GITHUB_STEP_SUMMARY"],"a") as f:
    print("256 × 256 Mesa software GLES, 5 fresh processes per model and version, same Neocari and Mesa. All 12 sampled RGBA frames match byte for byte.\n\n"+summary,file=f)

