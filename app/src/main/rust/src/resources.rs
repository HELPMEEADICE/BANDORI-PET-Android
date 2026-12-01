//! Resource access shared by loose APK assets and in-memory Zstd archives.
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Cursor};

use crate::texture::UploadTexture;

pub fn normalize_resource_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let (prefix, rest) = if let Some(rest) = path.strip_prefix("archive://") {
        ("archive://", rest)
    } else if let Some(rest) = path.strip_prefix('/') {
        ("/", rest)
    } else {
        ("", path.as_str())
    };
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|part| *part != "..") => {
                parts.pop();
            }
            ".." if prefix.is_empty() => parts.push(part),
            ".." => {}
            _ => parts.push(part),
        }
    }
    format!("{prefix}{}", parts.join("/"))
}

pub struct Resources {
    directory: String,
    files: HashMap<String, Vec<u8>>,
}

impl Resources {
    pub fn new(model_path: &str, files: HashMap<String, Vec<u8>>) -> Self {
        let path = normalize_resource_path(model_path);
        Self {
            directory: path.rsplit_once('/').map_or(".", |(dir, _)| dir).to_owned(),
            files: files
                .into_iter()
                .map(|(path, bytes)| (normalize_resource_path(&path), bytes))
                .collect(),
        }
    }

    pub fn resolve(&self, file: &str) -> String {
        normalize_resource_path(&format!("{}/{file}", self.directory))
    }

    pub fn read(&self, path: &str) -> Result<Cow<'_, [u8]>, String> {
        let path = normalize_resource_path(path);
        if let Some(bytes) = self.files.get(&path) {
            return Ok(Cow::Borrowed(bytes));
        }
        read_file(&path).map(Cow::Owned)
    }

    // Binary models and decoded PNGs are no longer needed in the archive map.
    pub fn take(&mut self, path: &str) -> Result<Vec<u8>, String> {
        let path = normalize_resource_path(path);
        self.files
            .remove(&path)
            .map_or_else(|| read_file(&path), Ok)
    }

    pub fn text(&self, path: &str) -> Result<Cow<'_, str>, String> {
        match self.read(path)? {
            Cow::Borrowed(bytes) => std::str::from_utf8(bytes)
                .map(Cow::Borrowed)
                .map_err(|error| format!("资源 {path} 不是 UTF-8: {error}")),
            Cow::Owned(bytes) => String::from_utf8(bytes)
                .map(Cow::Owned)
                .map_err(|error| format!("资源 {path} 不是 UTF-8: {error}")),
        }
    }

    pub fn textures(
        &mut self,
        paths: Vec<String>,
    ) -> impl ExactSizeIterator<Item = Result<UploadTexture, String>> + '_ {
        // Some manifests reference an atlas more than once. Keep its compressed
        // bytes until the last reference, while uploading each slot in order.
        let last_use: HashMap<_, _> = paths.iter().cloned().zip(0..).collect();
        paths.into_iter().enumerate().map(move |(index, path)| {
            let bytes = if last_use[&path] == index {
                self.files.remove(&path)
            } else {
                self.files.get(&path).cloned()
            };
            if let Some(bytes) = bytes {
                UploadTexture::png(path, Cursor::new(bytes))
            } else {
                let file = File::open(disk_path(&path)?)
                    .map_err(|error| format!("读取 {path} 失败: {error}"))?;
                UploadTexture::png(path, BufReader::new(file))
            }
        })
    }

    pub fn discard(&mut self, path: &str) {
        self.files.remove(path);
    }

    pub fn retain_paths<'a>(&mut self, paths: impl Iterator<Item = &'a str>) {
        if !self.files.is_empty() {
            let paths: HashSet<_> = paths.collect();
            self.files.retain(|path, _| paths.contains(path.as_str()));
        }
    }
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(disk_path(path)?).map_err(|error| format!("读取 {path} 失败: {error}"))
}

fn disk_path(path: &str) -> Result<&str, String> {
    if path.starts_with("archive://") {
        return Err(format!("模型归档中缺少资源: {path}"));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_preserve_scheme_and_resolve_relative_references() {
        let store = Resources::new("archive://香澄/costume/model.json", HashMap::new());
        assert_eq!(
            store.resolve(".\\textures\\../face.png"),
            "archive://香澄/costume/face.png"
        );
        assert_eq!(
            store.resolve("../shared/idle.mtn"),
            "archive://香澄/shared/idle.mtn"
        );
        assert!(
            store
                .read(&store.resolve("missing.png"))
                .unwrap_err()
                .contains("归档")
        );
    }

    #[test]
    fn consumed_resources_are_released_without_affecting_other_files() {
        let mut store = Resources::new(
            "archive://a/model.json",
            HashMap::from([
                ("archive://a/texture.png".into(), vec![1, 2]),
                ("archive://a/idle.mtn".into(), vec![3]),
            ]),
        );
        assert_eq!(store.take("archive://a/texture.png").unwrap(), [1, 2]);
        assert!(store.read("archive://a/texture.png").is_err());
        assert_eq!(store.read("archive://a/idle.mtn").unwrap().as_ref(), [3]);
    }

    #[test]
    fn repeated_atlas_decodes_identical_rgba_for_each_slot_then_releases_its_source() {
        use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

        let pixels = [1, 2, 3, 0, 17, 67, 99, 255];
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&pixels, 2, 1, ExtendedColorType::Rgba8)
            .unwrap();
        let path = String::from("archive://a/texture.png");
        let mut store = Resources::new(
            "archive://a/model.json",
            HashMap::from([(path.clone(), png)]),
        );
        let textures = store.textures(vec![path.clone(), path.clone()]);
        assert_eq!(textures.len(), 2);
        for texture in textures {
            let texture = texture.unwrap().into_decoded().unwrap();
            assert_eq!((texture.width(), texture.height()), (2, 1));
            assert_eq!(texture.rgba(), pixels);
        }
        assert!(store.read(&path).is_err());
    }
}
