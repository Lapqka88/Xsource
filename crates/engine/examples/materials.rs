//! Local shader and source texture inspection. Does not export textures.
use anyhow::{Context, Result};
use std::{env, path::Path};
use vformats::{Limits, vmt, vtf};
use xsource::import::Content;

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let dir = args
        .next()
        .context("materials GAME_DIR [VMT_PATH_FILTER...]")?;
    let mut fs = Content::default();
    fs.mount_game(Path::new(&dir))?;
    let filters: Vec<_> = args.map(|s| s.to_ascii_lowercase()).collect();
    if let Some(key) = filters.first().filter(|s| s.ends_with(".mdl")) {
        let scene = xsource::import::open(fs, key)?;
        for mesh in &scene.meshes {
            let Some(rig) = mesh.skeleton.as_ref() else {
                continue;
            };
            for (id, m) in scene.materials.iter().enumerate() {
                let mut bounds = xsource::Bounds::default();
                let mut low = glam::Vec2::splat(f32::INFINITY);
                let mut high = -low;
                let mut count = 0;
                for (v, skin) in mesh
                    .vertices
                    .iter()
                    .zip(&rig.vertices)
                    .filter(|(v, _)| v.material as usize == id)
                {
                    bounds.include(skin.bind_pos);
                    low = low.min(v.uv);
                    high = high.max(v.uv);
                    count += 1;
                }
                if count > 0 {
                    println!(
                        "{} style={} vertices={} uv={low:.2}..{high:.2} bind={:.2}..{:.2}",
                        m.name, m.style, count, bounds.min, bounds.max
                    );
                }
            }
        }
        return Ok(());
    }
    let mut hits = 0;
    let limits = Limits::default();
    for path in fs
        .list()
        .into_iter()
        .filter(|p| {
            p.starts_with("materials/")
                && p.ends_with(".vmt")
                && filters.iter().any(|f| p.contains(f))
        })
        .take(500)
    {
        let Ok(raw) = fs.read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&raw);
        let Ok(doc) = vmt::parse(
            text.trim_start_matches('\u{feff}').trim_end_matches('\0'),
            &limits,
        ) else {
            continue;
        };
        println!("{path} [{:?}]", doc.shader);
        hits += 1;
        for pair in doc.kv.pairs {
            let key = pair.key.to_ascii_lowercase();
            let Some(value) = pair.value.as_str() else {
                continue;
            };
            let name = value.to_ascii_lowercase().replace('\\', "/");
            if matches!(
                key.as_str(),
                "$ssbump"
                    | "$iris"
                    | "$bumpmap"
                    | "$normalmap"
                    | "$basetexture"
                    | "$corneatexture"
                    | "$detail"
                    | "$phong"
                    | "$dudvmap"
                    | "$bumpmap2"
                    | "$lightwarptexture"
                    | "$selfillum"
                    | "$basetexture2"
                    | "$bumpmaptransform"
                    | "$iris_scale"
                    | "$halflambert"
                    | "$ambientoccltexture"
            ) {
                let texture = format!(
                    "materials/{}.vtf",
                    name.trim_start_matches("materials/")
                        .trim_end_matches(".vtf")
                );
                let info = fs
                    .read(&texture)
                    .ok()
                    .and_then(|bytes| {
                        vtf::parse(&bytes, &limits).ok().map(|t| {
                            if key == "$iris"
                                && let Ok(img) = t.decode_rgba(0, 0, 0, &limits)
                            {
                                let row = (t.height() / 2 * t.width()) as usize;
                                let stats = (0..9)
                                    .map(|i| {
                                        let x = (t.width() as usize - 1) * i / 8;
                                        let off = (row + x) * 4;
                                        let p = &img.rgba[off..off + 4];
                                        (
                                            (u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]))
                                                / 3,
                                            p[3],
                                        )
                                    })
                                    .collect::<Vec<_>>();
                                println!("  iris mean/opacity {stats:?}");
                            }
                            format!(
                                "{}x{} {:?} flags={:x} frames={}",
                                t.width(),
                                t.height(),
                                t.format(),
                                t.flags(),
                                t.frame_count()
                            )
                        })
                    })
                    .unwrap_or_default();
                println!("  {key} {name} {info}");
            }
        }
    }
    println!("{hits} materials");
    Ok(())
}
