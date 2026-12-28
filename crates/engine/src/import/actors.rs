//! Index only assets already mounted by the user. Categories are hints for
//! browsing HL2. Other games and unrecognised models remain searchable.
use super::Content;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    Cast,
    Citizens,
    Creatures,
    Other,
}

pub fn group(path: &str) -> Group {
    let name = path
        .strip_prefix("models/")
        .unwrap_or(path)
        .trim_end_matches(".mdl");
    match name {
        "alyx"
        | "barney"
        | "breen"
        | "eli"
        | "gman"
        | "gman_high"
        | "kleiner"
        | "monk"
        | "mossman"
        | "odessa"
        | "police"
        | "police_cheaple"
        | "combine_soldier"
        | "combine_soldier_prisonguard"
        | "combine_super_soldier"
        | "soldier_stripped"
        | "player"
        | "stalker" => Group::Cast,
        _ if name.starts_with("humans/") => Group::Citizens,
        "vortigaunt" | "vortigaunt_slave" | "dog" | "advisor" | "antlion" | "antlion_guard"
        | "barnacle" | "combine_dropship" | "combine_helicopter" | "combine_scanner"
        | "combine_strider" | "crow" | "gunship" | "headcrab" | "headcrabblack"
        | "headcrabclassic" | "ichthyosaur" | "lamarr" | "leech" | "manhack" | "mortarsynth"
        | "pigeon" | "roller" | "seagull" | "shield_scanner" | "synth" => Group::Creatures,
        _ if name.starts_with("zombie/")
            || name.starts_with("combine_turrets/")
            || name.starts_with("combine_camera/") =>
        {
            Group::Creatures
        }
        _ => Group::Other,
    }
}

/// A model needs vertex data. Do not list animation-only MDLs as actors.
pub fn catalog(fs: &Content) -> Vec<String> {
    let mut keys: Vec<_> = fs
        .keys()
        .filter(|k| {
            k.starts_with("models/")
                && k.strip_suffix(".mdl")
                    .is_some_and(|stem| fs.exists(&format!("{stem}.vvd")))
        })
        .map(str::to_owned)
        .collect();
    keys.sort_unstable_by(|a, b| group(a).cmp(&group(b)).then_with(|| a.cmp(b)));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_geometry_only_and_preserve_index_after_failed_import() {
        let mut fs = Content::default();
        for path in [
            "models/test.mdl",
            "models/test.vvd",
            "models/anim.mdl",
            "models/humans/a.mdl",
            "models/humans/a.vvd",
        ] {
            fs.add(path, vec![]);
        }
        let before = catalog(&fs);
        assert_eq!(before, ["models/humans/a.mdl", "models/test.mdl"]);
        assert!(fs.preview_model("../models/test.mdl").is_err());
        assert!(fs.preview_model("models/test.mdl").is_err());
        assert_eq!(catalog(&fs), before);
    }
}
