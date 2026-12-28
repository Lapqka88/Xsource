//! Validate the exact concatenated shaders and host buffer layout without
//! requiring a window system, mounted content or GPU in CI.
use super::*;
use wgpu::naga::{
    self,
    valid::{Capabilities, ValidationFlags, Validator},
};

fn check(prefix: &str, source: &str) {
    let text = format!("{prefix}{}\n{source}", include_str!("common.wgsl"));
    let module = naga::front::wgsl::parse_str(&text)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    for (_, ty) in module.types.iter() {
        let naga::TypeInner::Struct { span, .. } = &ty.inner else {
            continue;
        };
        let expected = match ty.name.as_deref() {
            Some("Uniform") => size_of::<Uniform>(),
            Some("Surface") => size_of::<atlas::Surface>(),
            _ => continue,
        };
        assert_eq!(
            *span as usize, expected,
            "WGSL/Rust type size mismatch for {:?}",
            ty.name
        );
    }
}
#[test]
fn both_world_paths_match_host_layout() {
    check("", include_str!("ordnance.wgsl"));
    check(
        "",
        concat!(
            include_str!("world.wgsl"),
            "\n",
            include_str!("raster.wgsl")
        ),
    );
    check(
        "enable wgpu_ray_query;\n",
        concat!(
            include_str!("world.wgsl"),
            "\n",
            include_str!("world_rt.wgsl")
        ),
    );
}
#[test]
fn frame_passes_validate_with_common_uniforms() {
    check("", include_str!("post.wgsl"));
    check("", include_str!("compose.wgsl"));
    check("", include_str!("taau.wgsl"));
}
