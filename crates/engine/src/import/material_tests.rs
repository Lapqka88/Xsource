use super::*;
use std::fs;

fn vtf_pixel(rgba: [u8; 4]) -> Vec<u8> {
    let mut buf = vec![0u8; 80];
    buf[..4].copy_from_slice(b"VTF\0");
    buf[4] = 7;
    buf[8] = 2;
    buf[12] = 80;
    buf[16] = 1;
    buf[18] = 1;
    buf[24] = 1;
    buf[56] = 1;
    buf[57..61].fill(0xff);
    buf[63] = 1;
    buf.extend(rgba);
    buf
}

#[test]
fn exponent_and_specular_masks_keep_cutout_alpha_independent() {
    for (key, alpha) in [("steel", "0"), ("fence", "1")] {
        let mut fs = Content::default();
        fs.add("materials/paint.vtf", vtf_pixel([94, 55, 42, 17]));
        fs.add("materials/normal.vtf", vtf_pixel([128, 128, 255, 75]));
        fs.add("materials/exp.vtf", vtf_pixel([96, 0, 0, 255]));
        fs.add(&format!("materials/{key}.vmt"),format!(r#"VertexLitGeneric {{ "$phong" "1" "$basetexture" "paint" "$bumpmap" "normal" "$phongexponenttexture" "exp" "$alphatest" "{alpha}" }}"#).into_bytes());
        let scene = crate::import::open(fs, &format!("materials/{key}.vmt")).unwrap();
        let m = scene.materials.iter().find(|m| m.name == key).unwrap();
        assert_eq!(m.detail.normal.as_ref().unwrap().pixels[3], 75);
        let a = m.texture.as_ref().unwrap().pixels[3];
        if alpha == "0" {
            assert_eq!(m.style, crate::Material::PHONG_MASK);
            assert!((95..=128).contains(&a));
        } else {
            assert_ne!(m.style, crate::Material::PHONG_MASK);
            assert_eq!(a, 17);
        }
    }
}

#[test]
fn vmt_contact_surface_survives_without_model_physics() {
    let mut fs = Content::default();
    fs.add("materials/plate.vtf", vtf_pixel([255; 4]));
    fs.add(
        "materials/plate.vmt",
        br#"LightmappedGeneric { "$basetexture" "plate" "$surfaceprop" "MetalPanel" }"#.to_vec(),
    );
    let scene = crate::import::open(fs, "materials/plate.vmt").unwrap();
    assert_eq!(
        crate::sim::materials::surface(&scene.entities[0])
            .unwrap()
            .key,
        "steel"
    );
}

#[test]
fn water_and_vmt_patches_resolve_linear_vectors_and_report_bad_bumps() {
    let dir = std::env::temp_dir().join(format!("xsource-bumps-{}", std::process::id()));
    let mats = dir.join("materials");
    fs::create_dir_all(&mats).unwrap();
    let files = [
        ("layer.vtf", vtf_pixel([32, 88, 249, 255])),
        ("relief.vtf", vtf_pixel([128, 128, 255, 42])),
        ("red.vtf", vtf_pixel([255, 0, 0, 220])),
        (
            "water.vmt",
            br#"Water { "$normalmap" "materials/relief.vtf" }"#.to_vec(),
        ),
        (
            "layer.vmt",
            br#"LightmappedGeneric { "$BaseTexture" "layer" "$BumpMap" "red" }"#.to_vec(),
        ),
        (
            "patched.vmt",
            br#"Patch { "include" "materials/layer.vmt" "replace" { "$bumpmap" "relief" } }"#
                .to_vec(),
        ),
        (
            "bad.vmt",
            br#"VertexLitGeneric { "$basetexture" "layer" "$bumpmap" "missing" }"#.to_vec(),
        ),
        (
            "ss.vmt",
            br#"LightmappedGeneric { "$basetexture" "layer" "$bumpmap" "red" "$ssbump" "1" }"#
                .to_vec(),
        ),
    ];
    for (name, data) in &files {
        fs::write(mats.join(name), data).unwrap();
    }
    let mut assets = Content::default();
    assets.mount(&dir).unwrap();
    let water = load_material(&assets, "water", 128).unwrap().material;
    assert_eq!(water.style, 8);
    assert_eq!(water.detail.normal.unwrap().pixels, [128, 128, 255, 42]);
    let patched = load_material(&assets, "patched", 128).unwrap().material;
    assert_eq!(patched.texture.unwrap().pixels, [32, 88, 249, 255]);
    assert_eq!(patched.detail.normal.unwrap().pixels, [128, 128, 255, 42]);
    let bad = load_material(&assets, "bad", 128).unwrap();
    assert!(bad.material.texture.is_some() && bad.normal_error.is_some());
    let ss = load_material(&assets, "ss", 128).unwrap().material;
    assert_eq!(&ss.detail.normal.unwrap().pixels[2..], &[201, 220]);
    for (name, _) in files {
        fs::remove_file(mats.join(name)).unwrap();
    }
    fs::remove_dir(mats).unwrap();
    fs::remove_dir(dir).unwrap();
}
