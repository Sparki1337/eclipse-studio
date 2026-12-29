//! Сбор доказательств наличия встроенной генерации кадров (DLSS FG, FSR FG, XeFG)
//! для рекомендаций профилей «БЕЗ FG» и «С FG».

use std::{fs, path::Path, sync::OnceLock};

struct ExeMarkerSets {
    spatial_fsr: super::NeedleSet,
    exe_fg: super::NeedleSet,
    partial: super::NeedleSet,
    other_fg: super::NeedleSet,
    upscale: super::NeedleSet,
}

fn exe_marker_sets() -> &'static ExeMarkerSets {
    static SETS: OnceLock<ExeMarkerSets> = OnceLock::new();
    SETS.get_or_init(|| ExeMarkerSets {
        spatial_fsr: super::marker_needle_set(&["r.FidelityFX.FSR.PrimaryUpscale"]),
        exe_fg: super::marker_needle_set(&[
            "slDLSSGSetOptions",
            "slDLSSGGetState",
            "r.Streamline.DLSSG.Enable",
        ]),
        partial: super::marker_needle_set(&[
            "nvngx_dlssg.dll",
            "sl.dlss_g.dll",
            "DLSSFrameGeneration",
        ]),
        other_fg: super::marker_needle_set(&[
            "ffxFsr3ContextConfigureFrameGeneration",
            "ffxFrameInterpolationContextCreate",
            "xefgSwapChainSetEnabled",
            "r.FidelityFX.FI.Enabled",
        ]),
        upscale: super::marker_needle_set(&[
            "nvngx_dlss.dll",
            "ffxFsr2ContextDispatch",
            "xessD3D12Execute",
        ]),
    })
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct FgEvidence {
    pub(super) incomplete: bool,
    pub(super) spatial_fsr: bool,
    upscale: bool,
    dlssg: bool,
    plugin: bool,
    interposer: bool,
    exe_fg: bool,
    other_fg: bool,
    partial: bool,
}

impl FgEvidence {
    /// Объединяет результаты анализа исполняемого файла с результатами сканирования DLL.
    pub(super) fn merge_exe(&mut self, exe: Self) {
        self.incomplete |= exe.incomplete;
        self.spatial_fsr |= exe.spatial_fsr;
        self.exe_fg |= exe.exe_fg;
        self.other_fg |= exe.other_fg;
        self.partial |= exe.partial;
        self.upscale |= exe.upscale;
        self.dlssg |= exe.dlssg;
    }

    pub(super) fn observe_dll(&mut self, root: &Path, path: &Path, name: &str) {
        let flag = match name {
            "nvngx_dlss.dll"
            | "sl.dlss.dll"
            | "libxess.dll"
            | "libxess_dx11.dll"
            | "ffx_fsr2_api_x64.dll"
            | "amd_fidelityfx_upscaler_dx12.dll"
            | "amd_fidelityfx_upscaler_vk.dll" => &mut self.upscale,
            "nvngx_dlssg.dll" => &mut self.dlssg,
            "sl.dlss_g.dll" | "sl.dlssg.dll" => &mut self.plugin,
            "sl.interposer.dll" => &mut self.interposer,
            "libxess_fg.dll"
            | "libxefg.dll"
            | "amd_fidelityfx_framegeneration_dx12.dll"
            | "amd_fidelityfx_framegeneration_vk.dll" => &mut self.other_fg,
            "dlssframegenplugind3d.dll" | "dlssg_to_fsr3_amd_is_better.dll" => &mut self.partial,
            _ => return,
        };
        // Копии в резервных папках, модах и самом OptiScaler не относятся к встроенной FG игры
        if path
            .strip_prefix(root)
            .unwrap_or(path)
            .parent()
            .is_some_and(|dir| {
                dir.iter().any(|part| {
                    let name = part.to_string_lossy().to_ascii_lowercase();
                    name.contains("backup")
                        || name.contains("optiscaler")
                        || matches!(
                            name.as_str(),
                            "mods" | "mod" | "reshade" | "dlssg-to-fsr3" | "dlssg-to-xefg"
                        )
                })
            })
        {
            return;
        }
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_file() && m.len() > 0 => *flag = true,
            _ => self.incomplete = true,
        }
    }

    pub(super) fn observe_exe(&mut self, data: &[u8]) {
        let sets = exe_marker_sets();
        // Пространственный FSR Unreal сам по себе не подтверждает временной апскейлер
        if !self.spatial_fsr {
            self.spatial_fsr = sets.spatial_fsr.any(data);
        }
        if !self.exe_fg {
            self.exe_fg = sets.exe_fg.any(data);
        }
        if !self.partial {
            self.partial = sets.partial.any(data);
        }
        if !self.other_fg {
            self.other_fg = sets.other_fg.any(data);
        }
        if !self.upscale {
            self.upscale = sets.upscale.any(data);
        }
    }

    pub(super) fn has_dlss_fg(&self) -> bool {
        self.dlssg && ((self.plugin && self.interposer) || self.exe_fg)
    }

    pub(super) fn assessment(&self) -> &'static str {
        if self.has_dlss_fg() {
            "dlssG"
        } else if self.dlssg || self.plugin || self.exe_fg || self.partial {
            "partial"
        } else if self.other_fg {
            "other"
        } else if self.upscale && !self.incomplete {
            "upscalerOnly"
        } else {
            "unknown"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scan_game_graphics;
    use super::*;

    #[test]
    fn profile_evidence() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let exe = root.join("ROTTR.exe");
        let scan = || scan_game_graphics(root, &exe, true).1.assessment();
        assert_eq!(scan(), "unknown");
        fs::write(&exe, b"MZnvngx_dlss.dll").unwrap();
        fs::write(root.join("nvngx_dlss.dll"), b"test").unwrap();
        assert_eq!(scan(), "upscalerOnly");
        fs::write(root.join("libxess_fg.dll"), b"test").unwrap();
        assert_eq!(scan(), "other");
        fs::write(root.join("nvngx_dlssg.dll"), b"test").unwrap();
        assert_eq!(scan(), "partial");
        fs::write(
            &exe,
            "slDLSSGSetOptions"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(scan(), "dlssG");
        fs::write(&exe, b"test").unwrap();
        let plugins = root.join("Plugins");
        fs::create_dir(&plugins).unwrap();
        fs::write(plugins.join("sl.dlss_g.dll"), b"test").unwrap();
        fs::write(plugins.join("sl.interposer.dll"), b"test").unwrap();
        assert_eq!(scan(), "dlssG");
    }

    #[test]
    #[ignore = "требуются переменные CGS_FG_TEST_EXE и CGS_FG_EXPECTED"]
    fn scan_local_game_when_requested() {
        let Some(exe) = std::env::var_os("CGS_FG_TEST_EXE") else {
            return;
        };
        let path = Path::new(&exe);
        let (tags, fg) = scan_game_graphics(path.parent().unwrap(), path, true);
        println!("Detected {tags:?} / {}", fg.assessment());
        assert_eq!(fg.assessment(), std::env::var("CGS_FG_EXPECTED").unwrap());
    }
}
