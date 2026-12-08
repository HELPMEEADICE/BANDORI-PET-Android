"""Exercise the production JNI resource loader against a real JVM with a small heap."""

import os
import pathlib
import subprocess

native = pathlib.Path("head/app/src/main/rust/src")
work = pathlib.Path(os.environ["RUNNER_TEMP"]) / "jni-probe"
(work / "src").mkdir(parents=True)
android = (native / "android.rs").read_text()
resources = (native / "resources.rs").read_text()
preparation = android[
    android.index("fn jni_catch"):android.index(
        '#[unsafe(no_mangle)]\npub extern "system" fn Java_com_bandori_pet_live2d_NativeLive2D_create('
    )
]
load = android[
    android.index(
        '#[unsafe(no_mangle)]\npub extern "system" fn Java_com_bandori_pet_live2d_NativeLive2D_loadModel('
    ):android.index(
        '#[unsafe(no_mangle)]\npub extern "system" fn Java_com_bandori_pet_live2d_NativeLive2D_setRenderOptions('
    )
]
storage = android[android.index("type ModelResources"):android.index("fn registry")]
normalization = resources[resources.index("pub fn normalize_resource_path"):resources.index("pub struct Resources")]
(work / "Cargo.toml").write_text("""
[package]
name = "resource-probe"
version = "0.1.0"
edition = "2024"
[lib]
crate-type = ["cdylib"]
[dependencies]
jni = { version = "=0.21.1", default-features = false }
bytemuck = "1"
""")
(work / "src/lib.rs").write_text("""
#![allow(non_snake_case)]
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::sync::atomic::{AtomicI64, Ordering};
use jni::JNIEnv;
use jni::objects::{JByteArray, JObject, JString, JValue};
use jni::signature::{Primitive, ReturnType};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jint, jlong};
mod ffi {
    pub fn log_error(message: &str) {
        eprintln!("{message}");
    }
}
struct Target;
fn renderer(handle: jlong) -> Option<Target> {
    (handle == 1).then_some(Target)
}
impl Target {
    fn set_error(&self, error: String) { panic!("{error}") }
    fn load_model(&self, path: String, resources: ModelResources) {
        assert_eq!(path, "archive://models/雪/model.json");
        assert_eq!(resources.len(), 6);
        assert!(resources["archive://models/雪/empty"].is_empty());
        for file in 0..5 {
            let key = format!("archive://models/雪/file{file}.png");
            let data = &resources[&key];
            assert_eq!(data.len(), (16 << 20) + 137);
            assert!(data.iter().enumerate().all(|(offset, &byte)| {
                byte == ((offset + file) % 251) as u8
            }));
        }
    }
}
""" + storage + normalization + preparation + load)
(work / "NativeLive2D.java").write_text("""
package com.bandori.pet.live2d;

public final class NativeLive2D {
    private native long createModelResources();
    private native boolean readModelResource(long resources, String path, int size, byte[] scratch, ModelResourceInput input);
    private native boolean loadModel(long renderer, String modelPath, long resources);
    private native void releaseModelResources(long resources);

    private record ModelResourceInput(int size, int seed, byte[] scratch, int[] offset, boolean cancel) {
        public int readChunk(int limit) {
            if (cancel && offset[0] > 0) throw new java.util.concurrent.CancellationException();
            if (offset[0] >= size) return -1;
            int count = Math.min(Math.min(limit, size - offset[0]), 31337);
            for (int i = 0; i < count; i++) scratch[i] = (byte) ((offset[0] + i + seed) % 251);
            offset[0] += count;
            return count;
        }
    }

    private static void check(boolean value) {
        if (!value) throw new AssertionError();
    }

    public static void main(String[] args) {
        System.load(args[0]);
        NativeLive2D bridge = new NativeLive2D();
        byte[] scratch = new byte[128 << 10];
        String root = "archive://models/雪/";
        long cancelled = bridge.createModelResources();
        try {
            check(bridge.readModelResource(cancelled, root + "bad", 200000, scratch,
                new ModelResourceInput(200000, 0, scratch, new int[1], true)));
            throw new AssertionError("expected cancellation");
        } catch (java.util.concurrent.CancellationException expected) {
            bridge.releaseModelResources(cancelled);
        }
        check(!bridge.loadModel(1, root + "model.json", cancelled));

        long resources = bridge.createModelResources();
        try {
            check(!bridge.readModelResource(resources, root + "truncated", 16, scratch,
                new ModelResourceInput(15, 0, scratch, new int[1], false)));
            for (int file = 0; file < 5; file++) {
                int size = (16 << 20) + 137;
                check(bridge.readModelResource(resources, root + "file" + file + ".png", size, scratch,
                    new ModelResourceInput(size, file, scratch, new int[1], false)));
            }
            check(bridge.readModelResource(resources, root + "empty", 0, scratch,
                new ModelResourceInput(0, 0, scratch, new int[1], false)));
            check(bridge.loadModel(1, root + "model.json", resources));
            check(!bridge.loadModel(1, root + "model.json", resources));
        } finally {
            bridge.releaseModelResources(resources);
        }
        System.out.println("80 MiB of exact resource bytes verified with a 32 MiB Java heap. Cancellation, truncation and one-shot handoff verified.");
    }
}
""")
subprocess.run(["cargo", "build", "--release"], cwd=work, check=True)
subprocess.run(["javac", "-encoding", "UTF-8", "-d", ".", "NativeLive2D.java"], cwd=work, check=True)
subprocess.run(
    ["java", "-Xmx32m", "-Xcheck:jni", "com.bandori.pet.live2d.NativeLive2D",
     work / "target/release/libresource_probe.so"],
    cwd=work,
    check=True,
)
