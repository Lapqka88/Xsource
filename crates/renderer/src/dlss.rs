//! Temporal upscaling presets, Halton jitter sequence and NVIDIA DLSS runtime detection.
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpscaleMode {
    #[default]
    Off,
    TaauNative,
    TaauQuality,
    TaauBalanced,
    TaauPerformance,
    TaauUltra,
}

impl UpscaleMode {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::TaauNative,
        Self::TaauQuality,
        Self::TaauBalanced,
        Self::TaauPerformance,
        Self::TaauUltra,
    ];

    pub fn scale(self) -> f32 {
        match self {
            Self::Off | Self::TaauNative => 1.0,
            Self::TaauQuality => 1.0 / 1.5,
            Self::TaauBalanced => 1.0 / 1.7,
            Self::TaauPerformance => 0.5,
            Self::TaauUltra => 1.0 / 3.0,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Off => "Выкл (FXAA)",
            Self::TaauNative => "TAAU Нативный (100%)",
            Self::TaauQuality => "TAAU Качество (67%)",
            Self::TaauBalanced => "TAAU Баланс (58%)",
            Self::TaauPerformance => "TAAU Произв. (50%)",
            Self::TaauUltra => "TAAU Ультра (33%)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Off => "FXAA",
            Self::TaauNative => "TAAU 100%",
            Self::TaauQuality => "TAAU Q",
            Self::TaauBalanced => "TAAU B",
            Self::TaauPerformance => "TAAU P",
            Self::TaauUltra => "TAAU U",
        }
    }

    pub fn is_temporal(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn internal_size(self, output: [u32; 2]) -> [u32; 2] {
        let s = self.scale();
        [
            ((output[0] as f32 * s).round() as u32).clamp(64, output[0].max(64)),
            ((output[1] as f32 * s).round() as u32).clamp(64, output[1].max(64)),
        ]
    }

    pub fn from_cli(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "fxaa" => Some(Self::Off),
            "native" | "dlaa" | "taau" => Some(Self::TaauNative),
            "quality" | "q" => Some(Self::TaauQuality),
            "balanced" | "b" => Some(Self::TaauBalanced),
            "performance" | "perf" | "p" => Some(Self::TaauPerformance),
            "ultra" | "u" => Some(Self::TaauUltra),
            _ => None,
        }
    }
}

fn halton(mut index: u32, base: u32) -> f32 {
    let mut f = 1.0_f32;
    let mut r = 0.0_f32;
    while index > 0 {
        f /= base as f32;
        r += f * (index % base) as f32;
        index /= base;
    }
    r
}

/// 16-sample Halton(2, 3) sub-pixel camera jitter in [-0.5, 0.5] pixels.
pub fn halton_jitter(frame_index: u32) -> [f32; 2] {
    let idx = (frame_index % 16) + 1;
    [halton(idx, 2) - 0.5, halton(idx, 3) - 0.5]
}

#[derive(Clone, Debug)]
pub struct DlssStatus {
    pub nvidia_gpu: bool,
    pub streamline_dll_found: bool,
    pub dlss_dll_found: bool,
    pub active: bool,
    pub summary: String,
}

fn has_file_in(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

/// Detects NVIDIA GPU and locally installed Streamline/NGX DLSS libraries.
/// Native DLSS execution requires an optional Streamline SDK adapter built
/// separately; until then, the engine runs its built-in WGSL TAAU backend.
pub fn detect_dlss(adapter_info: &wgpu::AdapterInfo) -> DlssStatus {
    let nvidia_gpu = adapter_info.vendor == 0x10DE;
    let mut search_dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        search_dirs.push(dir.to_owned());
    }
    if let Ok(cwd) = std::env::current_dir() {
        search_dirs.push(cwd);
    }
    if let Ok(sdk) = std::env::var("NVIDIA_STREAMLINE_SDK") {
        let p = Path::new(&sdk);
        search_dirs.push(p.join("bin/x64"));
        search_dirs.push(p.to_owned());
    }

    let streamline_dll_found = search_dirs
        .iter()
        .any(|d| has_file_in(d, "sl.interposer.dll"));
    let dlss_dll_found = search_dirs.iter().any(|d| has_file_in(d, "nvngx_dlss.dll"));

    let summary = if !nvidia_gpu {
        "Активен TAAU (WGSL). Нативный DLSS требует GPU NVIDIA.".into()
    } else if streamline_dll_found && dlss_dll_found {
        "GPU NVIDIA и DLL Streamline/DLSS найдены; активен WGSL TAAU (нативный interop в разработке)."
            .into()
    } else {
        "GPU NVIDIA готов. Активен WGSL TAAU; для DLSS нужен локальный NVIDIA Streamline SDK."
            .into()
    };

    DlssStatus {
        nvidia_gpu,
        streamline_dll_found,
        dlss_dll_found,
        active: false,
        summary,
    }
}
