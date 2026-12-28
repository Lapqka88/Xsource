//! A single skinned lab character. Profiles and panel dimensions are in mm.
//! Each bone pivots at the same anatomical landmark as its physical counterpart.
use super::{SEGMENTS, link};
use crate::{
    Entity, Kind, Mat4, Material, Mesh, Quat, Scene, Vec2, Vec3, Vertex,
    anim::{AnimationClip, Bone, BoneTrack, SequenceInfo, SkeletonData, SkinVertex},
    sim::units::to_hammer,
};
use glam::vec3;
use std::f32::consts::TAU;

fn skeleton(vertices: Vec<SkinVertex>) -> SkeletonData {
    let names = [
        "Pelvis",
        "Spine2",
        "Head1",
        "L_UpperArm",
        "L_Forearm",
        "L_Hand",
        "L_Thigh",
        "L_Calf",
        "L_Foot",
        "R_UpperArm",
        "R_Forearm",
        "R_Hand",
        "R_Thigh",
        "R_Calf",
        "R_Foot",
    ];
    let joints: [Vec3; SEGMENTS] = std::array::from_fn(|i| {
        to_hammer(if i == 0 {
            link(i).center
        } else {
            link(i).pivot
        })
    });
    let bones = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let parent = link(i).parent;
            Bone {
                name: format!("ValveBiped.Bip01_{name}"),
                parent: if i == 0 { -1 } else { parent as i32 },
                bind_pos: if i == 0 {
                    joints[i]
                } else {
                    joints[i] - joints[parent]
                },
                bind_rot: Quat::IDENTITY,
                inverse_bind: Mat4::from_translation(-joints[i]),
            }
        })
        .collect();
    SkeletonData {
        bones,
        vertices,
        face: None,
        attachments: Vec::new(),
        layers: Default::default(),
        // Keep the neutral pose available to the regular animation player.
        // All of the stride and impact response comes from the live body.
        clips: vec![AnimationClip {
            name: "idle".into(),
            fps: 1.,
            frame_count: 2,
            looping: true,
            tracks: vec![BoneTrack {
                bone: 0,
                positions: vec![joints[0]; 2],
                rotations: vec![Quat::IDENTITY; 2],
            }],
        }],
        sequences: vec![SequenceInfo {
            name: "idle".into(),
            activity: "ACT_IDLE".into(),
            clip_index: 0,
            looping: true,
            pose_param_x: None,
            pose_range_x: [0.; 2],
            blend_clips: vec![],
        }],
    }
}

struct Palette {
    knit: u32,
    graphite: u32,
    shell: u32,
    sole: u32,
    orange: u32,
    lens: u32,
    glow: u32,
}

impl Palette {
    fn new(scene: &mut Scene) -> Self {
        let mut add = |name: &str, rgb, roughness, metal, emission| {
            let name = format!("Вектор 02 / {name}");
            if let Some(i) = scene.materials.iter().position(|m| m.name == name) {
                return i as u32;
            }
            let i = scene.materials.len() as u32;
            scene.materials.push(Material {
                roughness,
                metal,
                emission,
                ..Material::new(&name, rgb)
            });
            i
        };
        Self {
            knit: add("Ткань", 0x11535b, 0.87, 0., 0.),
            graphite: add("Графит", 0x192331, 0.44, 0.32, 0.),
            shell: add("Керамика", 0xeee9d9, 0.33, 0.06, 0.),
            sole: add("Резина", 0x0d1520, 0.85, 0., 0.),
            orange: add("Сигнальная краска", 0xff5816, 0.42, 0.06, 0.),
            lens: add("Стекло", 0x081827, 0.15, 0.34, 0.),
            glow: add("Подсветка", 0x45fff2, 0.23, 0.14, 2.4),
        }
    }
}

#[derive(Clone, Copy)]
enum Binding {
    Fixed(usize),
    // Blend a flexible sleeve across all three bones, top to bottom.
    Sleeve(usize),
    Trunk,
}
use Binding::*;

impl Binding {
    fn weights(self, z: f32) -> ([u8; 3], [f32; 3]) {
        let (bones, upper, lower) = match self {
            Fixed(i) => return ([i as u8, 0, 0], [1., 0., 0.]),
            Trunk => ([2, 1, 0], 2, 1),
            Sleeve(i) => ([i, i + 1, i + 2], i + 1, i + 2),
        };
        let blend = |i| {
            let center = link(i).pivot.z * 1000.;
            let t = ((z - center) / 90. + 0.5).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let a = blend(upper);
        let b = blend(lower);
        (bones.map(|i| i as u8), [a, b - a, 1. - b])
    }
}

#[derive(Default)]
struct Suit {
    mesh: Mesh,
    skin: Vec<SkinVertex>,
}
impl Suit {
    fn vertex(&mut self, bind: Binding, p: Vec3, n: Vec3, material: u32) {
        let (bones, weights) = bind.weights(p.z);
        let pos = to_hammer(p * 0.001);
        self.mesh.vertex(Vertex::new(pos, n, Vec2::ZERO, material));
        self.skin.push(SkinVertex {
            bind_pos: pos,
            bind_normal: n,
            bones,
            weights,
        });
    }
    // Sweep superellipses through [height, fore/aft shift, depth radius,
    // width radius]. Cap vertices use a separate normal but identical weights.
    fn sweep(&mut self, bind: Binding, mat: u32, origin: Vec3, exponent: f32, rows: &[[f32; 4]]) {
        const N: usize = 16;
        let points: [Vec2; N] = std::array::from_fn(|j| {
            let d = Vec2::from_angle(TAU * j as f32 / N as f32);
            d * (d.x.abs().powf(exponent) + d.y.abs().powf(exponent)).powf(-1. / exponent)
        });
        let at = |row: usize, j: usize| {
            let [z, x, rx, ry] = rows[row];
            let u = points[j % N];
            origin + vec3(x + rx * u.x, ry * u.y, z)
        };
        let last = rows.len() - 1;
        let first = self.mesh.vertices.len();
        for r in 0..=last {
            for j in 0..N {
                let tangent = at(r, j + 1) - at(r, j + N - 1);
                let up = at((r + 1).min(last), j) - at(r.saturating_sub(1), j);
                self.vertex(bind, at(r, j), tangent.cross(up).normalize(), mat);
                if r < last {
                    let a = (first + r * N + j) as u32;
                    let b = (first + r * N + (j + 1) % N) as u32;
                    let k = N as u32;
                    self.mesh.indices.extend([a, b, b + k, a, b + k, a + k]);
                }
            }
        }
        for (r, normal) in [(0, Vec3::NEG_Z), (last, Vec3::Z)] {
            let start = self.mesh.vertices.len() as u32;
            for j in 0..N {
                self.vertex(bind, at(r, if r == 0 { N - 1 - j } else { j }), normal, mat);
                if j >= 2 {
                    self.mesh
                        .indices
                        .extend([start, start + j as u32 - 1, start + j as u32]);
                }
            }
        }
    }
    fn plate(&mut self, bone: usize, material: u32, center: Vec3, radii: Vec3) {
        let Vec3 { x, y, z } = radii;
        self.sweep(
            Fixed(bone),
            material,
            center,
            4.,
            &[
                [-z, 0., x * 0.72, y * 0.72],
                [-0.71 * z, 0., x, y],
                [0.71 * z, 0., x, y],
                [z, 0., x * 0.72, y * 0.72],
            ],
        );
    }

    fn core(&mut self, c: &Palette) {
        self.sweep(
            Trunk,
            c.knit,
            Vec3::ZERO,
            2.35,
            &[
                [830., -10., 70., 109.],
                [875., -8., 110., 159.],
                [937., -8., 122., 175.],
                [1010., -13., 102., 151.],
                [1058., -10., 93., 141.],
                [1100., -6., 93., 137.],
                [1210., 0., 108., 177.],
                [1330., -6., 114., 195.],
                [1440., -7., 105., 199.],
                [1480., -5., 87., 177.],
                [1520., 0., 72., 86.],
                [1542., 3., 64., 69.],
                [1590., 7., 63., 61.],
            ],
        );
        self.plate(0, c.graphite, vec3(-12., 0., 999.), vec3(111., 159., 27.));
        self.plate(0, c.shell, vec3(97., 0., 998.), vec3(12., 38., 22.));
        self.plate(0, c.orange, vec3(109., 0., 998.), vec3(4., 25., 8.));
        for z in [1113., 1152., 1191.] {
            self.plate(
                1,
                c.graphite,
                vec3(75. + (z - 1113.) * 0.14, 0., z),
                vec3(25., 81., 16.),
            );
        }
        self.sweep(
            Fixed(1),
            c.shell,
            Vec3::ZERO,
            2.45,
            &[
                [1205., 18., 105., 90.],
                [1231., 13., 118., 150.],
                [1332., 7., 133., 197.],
                [1408., 1., 131., 207.],
                [1459., -4., 117., 187.],
                [1500., -11., 93., 112.],
            ],
        );
        self.plate(1, c.graphite, vec3(0., 0., 1514.), vec3(97., 109., 19.));
        self.plate(1, c.orange, vec3(0., 0., 1529.), vec3(80., 97., 9.));
        self.plate(1, c.graphite, vec3(-114., 0., 1362.), vec3(39., 92., 121.));
        for z in [1335., 1360., 1385.] {
            self.plate(1, c.knit, vec3(-153., 0., z), vec3(4., 66., 6.));
        }
        // Split navigation light and the raised spine of the breastplate.
        self.plate(1, c.graphite, vec3(134., 0., 1367.), vec3(12., 61., 26.));
        self.plate(1, c.glow, vec3(147., 0., 1367.), vec3(2., 39., 5.));
        self.plate(1, c.orange, vec3(130., 0., 1271.), vec3(10., 11., 52.));
        for s in [-1., 1.] {
            self.plate(
                1,
                c.graphite,
                vec3(-4., s * 202., 1458.),
                vec3(62., 70., 44.),
            );
            self.plate(1, c.orange, vec3(0., s * 161., 998.), vec3(56., 14., 21.));
        }
    }
    fn helmet(&mut self, c: &Palette) {
        self.sweep(
            Fixed(2),
            c.shell,
            Vec3::ZERO,
            2.3,
            &[
                [1559., 38., 45., 41.],
                [1580., 28., 69., 63.],
                [1632., 9., 97., 91.],
                [1716., -2., 107., 99.],
                [1760., -14., 93., 91.],
                [1795., -20., 68., 71.],
                [1811., -20., 36., 36.],
                [1814., -20., 15., 17.],
            ],
        );
        self.sweep(
            Fixed(2),
            c.lens,
            Vec3::ZERO,
            2.9,
            &[
                [1624., 58., 47., 60.],
                [1642., 40., 77., 87.],
                [1689., 30., 90., 101.],
                [1721., 25., 87., 99.],
                [1737., 20., 73., 71.],
            ],
        );
        for s in [-1., 1.] {
            self.plate(2, c.glow, vec3(119., s * 33., 1686.), vec3(3., 21., 5.));
            self.plate(
                2,
                c.graphite,
                vec3(-35., s * 97., 1667.),
                vec3(35., 12., 44.),
            );
            self.plate(2, c.orange, vec3(-35., s * 109., 1667.), vec3(24., 6., 31.));
            self.plate(2, c.lens, vec3(-35., s * 114., 1667.), vec3(12., 5., 15.));
        }
        self.plate(2, c.knit, vec3(91., 0., 1592.), vec3(13., 42., 12.));
        self.plate(2, c.orange, vec3(-98., 0., 1700.), vec3(12., 29., 48.));
    }

    fn arm(&mut self, c: &Palette, i: usize, s: f32) {
        let axis = vec3(0., 265. * s, 0.);
        self.sweep(
            Sleeve(i),
            c.knit,
            axis,
            2.,
            &[
                [820., 1., 30., 18.],
                [880., -2., 39., 26.],
                [920., 0., 29., 26.],
                [965., 0., 34., 32.],
                [1071., 4., 46., 44.],
                [1134., -2., 44., 43.],
                [1170., -3., 38., 41.],
                [1216., 0., 45., 46.],
                [1320., 4., 54., 55.],
                [1422., -3., 58., 60.],
                [1475., -4., 50., 49.],
                [1509., -4., 20., 25.],
            ],
        );
        self.sweep(
            Fixed(i),
            c.shell,
            axis,
            2.7,
            &[
                [1368., -3., 57., 60.],
                [1398., -3., 69., 66.],
                [1461., -5., 70., 71.],
                [1500., -5., 57., 59.],
                [1518., -6., 40., 38.],
                [1525., -6., 17., 17.],
            ],
        );
        let stripe = if s > 0. { c.orange } else { c.graphite };
        self.plate(i, stripe, axis + vec3(0., 0., 1346.), vec3(56., 58., 17.));
        self.plate(
            i,
            c.graphite,
            axis + vec3(0., s * 67., 1431.),
            vec3(31., 9., 31.),
        );
        self.plate(
            i,
            stripe,
            axis + vec3(2., s * 76., 1431.),
            vec3(20., 4., 18.),
        );
        self.plate(
            i,
            c.glow,
            axis + vec3(2., s * 80., 1431.),
            vec3(11., 2., 4.),
        );
        self.plate(
            i + 1,
            c.graphite,
            axis + vec3(-35., 0., 1155.),
            vec3(18., 39., 40.),
        );
        self.sweep(
            Fixed(i + 1),
            c.shell,
            axis,
            2.7,
            &[
                [966., 0., 37., 36.],
                [993., 3., 41., 42.],
                [1082., 3., 51., 50.],
                [1110., 0., 47., 48.],
                [1124., 0., 43., 41.],
            ],
        );
        self.plate(
            i + 1,
            c.graphite,
            axis + vec3(0., 0., 956.),
            vec3(37., 36., 17.),
        );
        self.plate(
            i + 1,
            c.orange,
            axis + vec3(0., 0., 944.),
            vec3(36., 37., 7.),
        );
        self.plate(
            i + 1,
            c.lens,
            axis + vec3(2., s * 44., 1040.),
            vec3(22., 7., 35.),
        );
        self.plate(
            i + 1,
            c.glow,
            axis + vec3(2., s * 50., 1040.),
            vec3(5., 2., 19.),
        );
        let hand = i + 2;
        self.plate(
            hand,
            c.graphite,
            axis + vec3(0., 0., 879.),
            vec3(43., 28., 40.),
        );
        self.plate(
            hand,
            c.knit,
            axis + vec3(0., s * 25., 873.),
            vec3(37., 9., 27.),
        );
        self.plate(
            hand,
            c.sole,
            axis + vec3(45., -s * 13., 857.),
            vec3(14., 15., 32.),
        );
        for (finger, length) in [51., 66., 70., 63.].into_iter().enumerate() {
            let offset = axis + vec3(finger as f32 * 21. - 31., 0., 849.);
            self.sweep(
                Fixed(hand),
                c.sole,
                offset,
                2.8,
                &[
                    [-length, 0., 6., 8.],
                    [-length * 0.84, 0., 9., 11.],
                    [-length * 0.55, 0., 10., 12.],
                    [0., 0., 10., 14.],
                ],
            );
        }
    }

    fn leg(&mut self, c: &Palette, i: usize, s: f32) {
        let axis = vec3(0., s * 116., 0.);
        self.sweep(
            Sleeve(i),
            c.knit,
            axis,
            2.15,
            &[
                [48., 0., 39., 36.],
                [104., 0., 39., 37.],
                [160., 0., 43., 43.],
                [285., -7., 55., 51.],
                [370., -14., 60., 58.],
                [456., -4., 49., 51.],
                [504., 0., 51., 54.],
                [552., 4., 59., 58.],
                [689., 6., 79., 72.],
                [811., -4., 88., 82.],
                [902., -6., 78., 76.],
                [948., -7., 48., 48.],
            ],
        );
        self.plate(
            i,
            c.graphite,
            axis + vec3(0., s * 70., 734.),
            vec3(60., 22., 126.),
        );
        self.plate(
            i,
            c.shell,
            axis + vec3(0., s * 86., 744.),
            vec3(45., 15., 102.),
        );
        self.plate(
            i,
            c.orange,
            axis + vec3(0., s * 99., 744.),
            vec3(8., 4., 67.),
        );
        self.plate(
            i,
            c.graphite,
            axis + vec3(2., 0., 578.),
            vec3(63., 63., 19.),
        );
        self.plate(
            i + 1,
            c.graphite,
            axis + vec3(43., 0., 495.),
            vec3(31., 55., 59.),
        );
        self.plate(
            i + 1,
            c.shell,
            axis + vec3(66., 0., 495.),
            vec3(21., 49., 51.),
        );
        self.plate(
            i + 1,
            c.orange,
            axis + vec3(86., 0., 495.),
            vec3(3., 31., 6.),
        );
        self.sweep(
            Fixed(i + 1),
            c.shell,
            axis,
            2.45,
            &[
                [161., 5., 42., 43.],
                [201., 3., 48., 47.],
                [326., -4., 62., 60.],
                [390., -3., 67., 60.],
                [421., 4., 58., 53.],
                [435., 9., 48., 44.],
            ],
        );
        self.plate(
            i + 1,
            c.graphite,
            axis + vec3(-54., 0., 328.),
            vec3(24., 36., 68.),
        );
        self.plate(
            i + 1,
            c.orange,
            axis + vec3(1., 0., 156.),
            vec3(46., 46., 12.),
        );
        let foot = i + 2;
        self.sweep(
            Fixed(foot),
            c.sole,
            axis,
            3.8,
            &[
                [1., 43., 104., 51.],
                [6., 47., 122., 57.],
                [19., 52., 133., 61.],
                [30., 56., 128., 60.],
            ],
        );
        self.sweep(
            Fixed(foot),
            c.graphite,
            axis,
            3.2,
            &[
                [23., 49., 126., 58.],
                [45., 50., 129., 57.],
                [67., 30., 104., 54.],
                [93., 9., 77., 50.],
                [126., -2., 56., 47.],
                [135., -3., 45., 43.],
            ],
        );
        self.sweep(
            Fixed(foot),
            c.orange,
            axis,
            3.5,
            &[
                [19., 134., 52., 58.],
                [33., 136., 51., 58.],
                [53., 136., 45., 56.],
                [69., 124., 34., 48.],
                [75., 114., 27., 41.],
            ],
        );
        self.plate(
            foot,
            c.orange,
            axis + vec3(-66., 0., 62.),
            vec3(16., 47., 26.),
        );
        for (x, z) in [(70., 88.), (46., 100.)] {
            self.plate(foot, c.shell, axis + vec3(x, 0., z), vec3(7., 38., 7.));
        }
    }
}

pub(super) fn spawn(scene: &mut Scene, feet_m: Vec3, yaw_deg: f32) -> usize {
    let c = Palette::new(scene);
    let mut model = Suit::default();
    model.core(&c);
    model.helmet(&c);
    for (arm, side) in [(3, 1.), (9, -1.)] {
        model.arm(&c, arm, side);
        model.leg(&c, arm + 3, side);
    }
    model.mesh.skeleton = Some(skeleton(model.skin).into());
    let mut npc = Entity::new("Вектор 02", Kind::Prop, to_hammer(feet_m));
    npc.angles.y = yaw_deg;
    npc.solid = false;
    npc.mesh = Some(scene.meshes.len());
    npc.properties.extend([
        ("classname".into(), "npc_citizen".into()),
        ("displayname".into(), npc.name.clone()),
        ("xsource_active_ragdoll".into(), "1".into()),
        ("DefaultAnim".into(), "idle".into()),
    ]);
    scene.meshes.push(model.mesh.into());
    let id = scene.entities.len();
    scene.entities.push(npc);
    id
}

// Matching training carbine for the procedural suit. Dimensions in millimetres.
pub(super) fn trainer(scene: &mut Scene, view: bool) -> usize {
    let c = Palette::new(scene);
    let mut m = Suit::default();
    let mut plate = |material, x, y, z, w, d, h| {
        let p = if view {
            vec3(328., -137., -146.)
        } else {
            Vec3::ZERO
        };
        m.plate(0, material, p + vec3(x, y, z), vec3(w, d, h))
    };
    plate(c.graphite, 24., 0., 60., 132., 31., 40.);
    plate(c.sole, -9., 0., -13., 26., 20., 60.);
    plate(c.sole, -155., 0., 54., 54., 19., 14.);
    plate(c.graphite, -226., 0., 43., 32., 26., 44.);
    plate(c.sole, -257., 0., 36., 9., 28., 56.);
    plate(c.shell, 42., 0., 73., 108., 35., 21.);
    plate(c.graphite, 200., 0., 55., 60., 31., 32.);
    plate(c.graphite, 84., 0., -25., 34., 18., 65.);
    plate(c.orange, 84., 0., -85., 36., 20., 9.);
    plate(c.graphite, 273., 0., 60., 53., 13., 13.);
    plate(c.sole, 328., 0., 60., 26., 20., 20.);
    plate(c.orange, 301., 0., 60., 5., 18., 18.);
    for side in [-1., 1.] {
        for j in 0..5 {
            plate(c.sole, 168. + j as f32 * 18., side * 30., 61., 4., 3., 15.);
        }
        for j in 0..3 {
            plate(
                c.graphite,
                75. + j as f32 * 22.,
                side * 35.,
                74.,
                6.,
                2.,
                9.,
            );
        }
        plate(c.graphite, 12., side * 22., 118., 22., 5., 23.);
        plate(c.orange, -35., side * 35., 70., 13., 3., 16.);
    }
    plate(c.graphite, 13., 0., 141., 23., 26., 6.);
    // Leave the sight aperture open in first person.
    if !view {
        plate(c.lens, 12., 0., 116., 4., 18., 17.);
        plate(c.glow, 7., 0., 116., 1., 3., 3.);
    }
    for i in 0..8 {
        plate(c.sole, 55. + i as f32 * 12., 0., 99., 4., 22., 4.);
    }
    if view {
        // Glove and sleeve on the handguard, matching the training suit.
        plate(c.graphite, 181., 21., -4., 52., 39., 37.);
        for n in 0..4 {
            plate(
                c.sole,
                143. + n as f32 * 22.,
                39.,
                28.,
                10.,
                14.,
                31. - n as f32 * 2.,
            );
        }
        plate(c.graphite, 145., 47., 9., 34., 12., 16.);
        plate(c.shell, 144., 51., 8., 23., 10., 10.);
        plate(c.knit, 112., 58., -45., 56., 45., 41.);
        plate(c.graphite, 92., 69., -61., 38., 49., 42.);
        plate(c.orange, 94., 71., -62., 24., 51., 42.);
        for i in 0..9 {
            let f = i as f32;
            plate(
                c.knit,
                75. - f * 20.,
                84. + f * 17.,
                -81. - f * 12.,
                55.,
                51.,
                49.,
            );
        }
    }
    let mut entity = Entity::new("Импульс • ТК-4", Kind::Prop, Vec3::ZERO);
    entity.solid = false;
    entity.hidden = view;
    entity.mesh = Some(scene.meshes.len());
    entity.properties = if view {
        vec![("xsource_first_person".into(), "weapon_trainer".into())]
    } else {
        vec![("xsource_attachment".into(), "1".into())]
    };
    scene.meshes.push(m.mesh.into());
    scene.entities.push(entity);
    scene.entities.len() - 1
}
