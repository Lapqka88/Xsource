use std::sync::Arc;
use xsource::{Fog, Scene, Texture, Vec3};

fn pixel() -> Arc<Texture> {
    Arc::new(Texture {
        width: 1,
        height: 1,
        pixels: vec![128, 129, 254, 255],
    })
}

#[test]
fn xsc3_preserves_sky_fog_and_surface_data() {
    let mut scene = Scene::new("test");
    scene.environment.fog = Some(Fog {
        color: Vec3::splat(0.5),
        start: 60.,
        end: 450.,
        density: 0.7,
    });
    scene.environment.skybox = Some(std::array::from_fn(|_| pixel()));
    scene.materials[0].detail.normal = Some(pixel());
    scene.materials[0].detail.alpha_reference = Some(0.35);
    scene.materials[0].detail.translucent = true;
    let path = std::env::temp_dir().join(format!("xsource-test-env-{}.xscene", std::process::id()));
    scene.save(&path).unwrap();
    assert_eq!(&std::fs::read(&path).unwrap()[..4], b"XSC3");
    let loaded = Scene::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded.environment.skybox.unwrap()[3].pixels, pixel().pixels);
    assert_eq!(loaded.environment.fog.unwrap().density, 0.7);
    let detail = &loaded.materials[0].detail;
    assert!(detail.translucent);
    assert_eq!(detail.alpha_reference, Some(0.35));
    assert_eq!(detail.normal.as_ref().unwrap().pixels, pixel().pixels);
}

#[test]
fn reject_corrupt_materials_and_fog() {
    let mut scene = Scene::new("test");
    scene.materials[0].detail.normal = Some(Arc::new(Texture {
        width: 2,
        height: 1,
        pixels: vec![255; 4],
    }));
    assert!(scene.validate().is_err());
    scene.materials[0].detail.normal = None;
    scene.materials[0].detail.opacity = Some(f32::NAN);
    assert!(scene.validate().is_err());
    scene.materials[0].detail.opacity = None;
    scene.environment.fog = Some(Fog {
        color: Vec3::ZERO,
        start: 50.,
        end: 35.,
        density: 1.,
    });
    assert!(scene.validate().is_err());
}
