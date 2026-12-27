//! Presets describe requested quality. Native backends are selected only
//! after a successful capability check and are reported separately at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpscaleMode {
    #[default]
    Off,
    TaauNative,
    TaauQuality,
    TaauBalanced,
    TaauPerformance,
    TaauUltra,
    FsrNative,
    FsrQuality,
    FsrBalanced,
    FsrPerformance,
    Dlaa,
    DlssQuality,
    DlssBalanced,
    DlssPerformance,
    DlssUltra,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reconstructor {
    #[default]
    Raster,
    Taau,
    FidelityFx,
    Ngx,
}
use UpscaleMode::*;
impl UpscaleMode {
    pub const ALL: [Self; 15] = [
        Off,
        TaauNative,
        TaauQuality,
        TaauBalanced,
        TaauPerformance,
        TaauUltra,
        FsrNative,
        FsrQuality,
        FsrBalanced,
        FsrPerformance,
        Dlaa,
        DlssQuality,
        DlssBalanced,
        DlssPerformance,
        DlssUltra,
    ];

    pub fn backend(self) -> Reconstructor {
        match self {
            Off => Reconstructor::Raster,
            TaauNative | TaauQuality | TaauBalanced | TaauPerformance | TaauUltra => {
                Reconstructor::Taau
            }
            FsrNative | FsrQuality | FsrBalanced | FsrPerformance => Reconstructor::FidelityFx,
            Dlaa | DlssQuality | DlssBalanced | DlssPerformance | DlssUltra => Reconstructor::Ngx,
        }
    }

    pub fn fallback(self) -> Self {
        match self {
            FsrNative | Dlaa => TaauNative,
            FsrQuality | DlssQuality => TaauQuality,
            FsrBalanced | DlssBalanced => TaauBalanced,
            FsrPerformance | DlssPerformance => TaauPerformance,
            DlssUltra => TaauUltra,
            _ => self,
        }
    }
    pub fn scale(self) -> f32 {
        match self {
            Off | TaauNative | Dlaa | FsrNative => 1.,
            TaauQuality | FsrQuality | DlssQuality => 1. / 1.5,
            TaauBalanced | FsrBalanced => 1. / 1.7,
            DlssBalanced => 0.58,
            TaauPerformance | FsrPerformance | DlssPerformance => 0.5,
            TaauUltra | DlssUltra => 1. / 3.,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Off => "Нативное разрешение",
            TaauNative => "TAAU · Нативное",
            TaauQuality => "TAAU · Качество",
            TaauBalanced => "TAAU · Баланс",
            TaauPerformance => "TAAU · Скорость",
            TaauUltra => "TAAU · Макс. скорость",
            Dlaa => "NVIDIA DLAA",
            DlssQuality => "DLSS · Качество",
            DlssBalanced => "DLSS · Баланс",
            DlssPerformance => "DLSS · Скорость",
            DlssUltra => "DLSS · Макс. скорость",
            FsrNative => "FSR 3.1 · Нативное AA",
            FsrQuality => "FSR 3.1 · Качество",
            FsrBalanced => "FSR 3.1 · Баланс",
            FsrPerformance => "FSR 3.1 · Скорость",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Off => "1:1",
            TaauNative => "TAAU 100%",
            TaauQuality => "TAAU Q",
            TaauBalanced => "TAAU B",
            TaauPerformance => "TAAU P",
            TaauUltra => "TAAU U",
            FsrNative => "FSR AA",
            FsrQuality => "FSR Q",
            FsrBalanced => "FSR B",
            FsrPerformance => "FSR P",
            Dlaa => "DLAA",
            DlssQuality => "DLSS Q",
            DlssBalanced => "DLSS B",
            DlssPerformance => "DLSS P",
            DlssUltra => "DLSS U",
        }
    }
    pub fn is_temporal(self) -> bool {
        self != Off
    }
    pub fn internal_size(self, output: [u32; 2]) -> [u32; 2] {
        output.map(|x| ((x as f32 * self.scale()).round() as u32).clamp(x.min(64), x))
    }
    pub fn from_cli(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "fxaa" => Off,
            "native" | "taau" => TaauNative,
            "quality" | "q" => TaauQuality,
            "balanced" | "b" => TaauBalanced,
            "performance" | "perf" | "p" => TaauPerformance,
            "ultra" | "u" => TaauUltra,
            "dlss" | "dlss-quality" => DlssQuality,
            "dlaa" => Dlaa,
            "dlss-balanced" => DlssBalanced,
            "dlss-performance" => DlssPerformance,
            "dlss-ultra" => DlssUltra,
            "fsr" | "fsr-quality" | "fsr3" => FsrQuality,
            "fsr-native" => FsrNative,
            "fsr-balanced" => FsrBalanced,
            "fsr-performance" => FsrPerformance,
            _ => return None,
        })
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
    pub dlss_dll_found: bool,
    pub supported: bool,
    pub active: bool,
    pub summary: String,
}

pub fn detect_dlss(info: &wgpu::AdapterInfo) -> DlssStatus {
    let nvidia_gpu = info.vendor == 0x10de;
    let dlss_dll_found = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent().map(|dir| {
                dir.join(if cfg!(windows) {
                    "nvngx_dlss.dll"
                } else {
                    "libnvidia-ngx-dlss.so.310.9.1"
                })
            })
        })
        .is_some_and(|p| p.is_file());
    let summary = if !cfg!(feature = "dlss") {
        "DLSS не входит в эту сборку"
    } else if !nvidia_gpu {
        "Для DLSS нужна видеокарта NVIDIA RTX"
    } else if info.backend != wgpu::Backend::Vulkan {
        "DLSS требует Vulkan"
    } else if !dlss_dll_found {
        "Библиотека DLSS рядом с приложением не найдена"
    } else {
        "Расширения NVIDIA NGX недоступны"
    };
    DlssStatus {
        nvidia_gpu,
        dlss_dll_found,
        supported: false,
        active: false,
        summary: summary.into(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_and_vendor_modes_keep_their_identity() {
        assert_eq!(UpscaleMode::from_cli("dlaa"), Some(Dlaa));
        assert_eq!(Dlaa.backend(), Reconstructor::Ngx);
        assert_eq!(FsrNative.backend(), Reconstructor::FidelityFx);
        assert_eq!(DlssQuality.internal_size([1920, 1080]), [1280, 720]);
        for mode in UpscaleMode::ALL {
            assert!(matches!(
                mode.fallback().backend(),
                Reconstructor::Raster | Reconstructor::Taau
            ));
            assert_eq!(mode.internal_size([4, 1]), [4, 1]);
        }
    }
}
