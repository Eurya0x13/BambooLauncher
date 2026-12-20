//! Read-only advice until the user accepts a concrete set of instance changes.
use super::options::GameOptionsFile;
use crate::minecraft::settings::MemoryInfo;
use anyhow::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub struct Advice {
    pub gpu: String,
    pub measured: Option<u16>,
    pub scale: u8,
    pub distance: u8,
    pub heap: u32,
    pub available: u32,
}

impl Advice {
    fn derive(memory: MemoryInfo, modded: bool, scale: u8, gpu: String, mut fps: Vec<u16>) -> Self {
        fps.sort_unstable();
        let measured = (fps.len() >= 5).then(|| {
            let mid = fps.len() / 2;
            (fps[(fps.len() - 1) / 2] + fps[mid]).div_ceil(2)
        });
        let heap = MemoryInfo::allocation(Some(memory), Default::default(), modded);

        // A deliberate 30-fps cap is not evidence of GPU pressure. Leave the
        // current scale alone without a measured world sample and GPU identity.
        let pressure = !gpu.is_empty() && measured.is_some_and(|rate| rate < 30);

        let distance = if pressure || heap < 2048 {
            4
        } else if heap >= 4096 {
            8
        } else {
            6
        };

        Self {
            gpu,
            measured,
            scale: if pressure { scale.min(80) } else { scale },
            distance,
            heap,
            available: memory.available_mib,
        }
    }

    pub fn read(instance: &Path, modded: bool, scale: u8) -> Option<Self> {
        let memory = MemoryInfo::read()?;
        let mut gpu = String::new();
        let mut fps = Vec::new();

        if let Ok(mut file) = File::open(super::log_path(instance)) {
            const WINDOW: u64 = 128 * 1024;
            let mut data = Vec::new();
            (&mut file).take(WINDOW).read_to_end(&mut data).ok()?;
            let len = file.metadata().ok()?.len();
            if len > WINDOW * 2 {
                // Never turn the prefix of a cut-off sample (e.g. 120) into a low FPS reading.
                data.truncate(data.iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1));
                file.seek(SeekFrom::Start(len - WINDOW - 1)).ok()?;
                let mut tail = Vec::new();
                file.take(WINDOW + 1).read_to_end(&mut tail).ok()?;

                if let Some(start) = tail.iter().position(|&c| c == b'\n') {
                    data.extend_from_slice(&tail[start + 1..]);
                }
            } else if len > WINDOW {
                file.take(WINDOW).read_to_end(&mut data).ok()?;
            }

            for line in String::from_utf8_lossy(&data).lines() {
                if let Some(info) = line.strip_prefix("Bamboo graphics: ")
                    && (info.starts_with("GLES - ") || info.starts_with("Zink - "))
                {
                    let label = info.split(" / ").next()?;
                    let (_, renderer) = label.split_once(" - ")?;
                    gpu = if renderer.trim().is_empty() {
                        String::new()
                    } else {
                        label.chars().take(96).collect()
                    };
                }

                if let Some(value) = line.strip_prefix("Bamboo world fps: ")
                    && let Ok(rate @ 1..=500) = value.parse::<u16>()
                {
                    fps.push(rate);
                }
            }
        }

        Some(Self::derive(memory, modded, scale, gpu, fps))
    }
}

pub fn apply_distance(game: &Path, distance: u8) -> Result<()> {
    GameOptionsFile::open(game)?.set("renderDistance", Some(&distance.to_string()))
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/android_advice.rs"]
mod tests;
