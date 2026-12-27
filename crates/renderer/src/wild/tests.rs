use super::*;
use wgpu::naga::{
    self,
    valid::{Capabilities, ValidationFlags, Validator},
};
#[test]
fn outdoor_bindings_and_host_layout_match() {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    // pipeline() reserves the wild_ prefix for vertex pulling. An
    // unprefixed entry point would incorrectly require a vertex binding.
    for entry in &module.entry_points {
        if entry.stage == naga::ShaderStage::Vertex {
            assert!(entry.name.starts_with("wild_"), "{}", entry.name);
        }
    }
    let mut matched = 0;
    for (_, ty) in module.types.iter() {
        let naga::TypeInner::Struct { span, .. } = ty.inner else {
            continue;
        };
        let expected = match ty.name.as_deref() {
            Some("Uniform") => size_of::<crate::Uniform>(),
            Some("Stem") => size_of::<meadow::Stem>(),
            Some("Region") => size_of::<Meta>(),
            Some("Inst") => size_of::<Item>(),
            Some("Placement") => size_of::<mesh::Pose>(),
            Some("ScanVertex") => size_of::<mesh::Vertex>(),
            _ => continue,
        };
        assert_eq!(span as usize, expected, "{:?}", ty.name);
        matched += 1;
    }
    assert_eq!(matched, 6);
}
