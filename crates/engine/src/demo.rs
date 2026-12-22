//! A small original level built entirely out of editor primitives.
use crate::{Camera, Entity, Kind, Material, Mesh, Scene, Vec3, rgb8};
use glam::vec3;
use std::sync::Arc;

struct Yard(Scene);

const WALL: u32 = 0;
const STEEL: u32 = 1;
const ORANGE: u32 = 2;
const INK: u32 = 3;
const STRIPE: u32 = 4;
const WHITE: u32 = 5;
const GLASS: u32 = 6;
const SILVER: u32 = 7;
const YELLOW: u32 = 8;
const LIGHT: u32 = 9;
const VENT: u32 = 10;
const CYAN: u32 = 11;
const BLUE: u32 = 12;
const RUST: u32 = 13;
const GRAVEL: u32 = 14;
const SHUTTER: u32 = 15;
const RED: u32 = 16;
const CONCRETE: u32 = 17;

impl Yard {
    fn block(&mut self, name: &str, p: [f32; 3], s: [f32; 3], mat: u32) -> &mut Entity {
        self.0
            .entities
            .push(Entity::block(name, Vec3::from(p), Vec3::from(s), mat));
        self.0.entities.last_mut().unwrap()
    }
    fn pipe(&mut self, a: [f32; 3], b: [f32; 3], dia: f32, mat: u32) -> &mut Entity {
        let a = Vec3::from(a);
        let b = Vec3::from(b);
        let d = b - a;
        let e = self.block(
            "Труба",
            ((a + b) * 0.5).to_array(),
            [dia, dia, d.length()],
            mat,
        );
        e.mesh = Some(1);
        e.angles = vec3(
            d.truncate().length().atan2(d.z).to_degrees(),
            d.y.atan2(d.x).to_degrees(),
            0.,
        );
        e
    }
    fn group(&mut self, name: &str, solid: bool, build: impl FnOnce(&mut Self)) {
        let start = self.0.entities.len();
        build(self);
        let mut m = Mesh::default();
        for e in self.0.entities.drain(start..) {
            let mesh = &self.0.meshes[e.mesh.unwrap()];
            let offset = m.vertices.len() as u32;
            let mat = e.transform();
            let n = mat.inverse().transpose();
            for mut v in mesh.vertices.iter().copied() {
                v.pos = mat.transform_point3(v.pos);
                v.normal = n.transform_vector3(v.normal).normalize_or_zero();
                v.material = e.material.unwrap_or(v.material);
                m.vertex(v);
            }
            m.indices.extend(mesh.indices.iter().map(|i| i + offset));
        }
        let mut e = Entity::new(name, Kind::Prop, m.recenter());
        e.mesh = Some(self.0.meshes.len());
        e.solid = solid;
        self.0.meshes.push(Arc::new(m));
        self.0.entities.push(e);
    }
    fn label(&mut self, s: &str, x: f32, y: f32, z: f32, k: f32, mat: u32) {
        for (i, ch) in s.chars().enumerate() {
            let bits = match ch {
                '0' => [14, 27, 27, 27, 27, 27, 14],
                '7' => [31, 31, 3, 6, 12, 12, 12],
                'D' => [30, 27, 27, 27, 27, 27, 30],
                'O' => [14, 17, 17, 17, 17, 17, 14],
                'C' => [15, 16, 16, 16, 16, 16, 15],
                'K' => [17, 18, 20, 24, 20, 18, 17],
                'X' => [17, 17, 10, 4, 10, 17, 17],
                _ => [0; 7],
            };
            for (row, line) in bits.into_iter().enumerate() {
                for col in 0..5 {
                    if (line & (16 >> col)) != 0 {
                        self.block(
                            "Литера",
                            [x, y - (i * 6 + col) as f32 * k, z - row as f32 * k],
                            [0.5, k + 0.01, k + 0.01],
                            mat,
                        );
                    }
                }
            }
        }
    }
    fn container(&mut self, origin: [f32; 3], angle: f32, paint: u32) {
        self.group("Грузовой контейнер", true, |v| {
            v.block("Корпус", [0., 0., 0.], [226., 100., 100.], paint);
            for z in [-49., 49.] {
                for side in [-1., 1.] {
                    v.block("Каркас", [0., side * 51., z], [232., 5., 7.], STEEL);
                    v.block("Каркас", [side * 114., 0., z], [5., 100., 7.], STEEL);
                    for end in [-1., 1.] {
                        v.block("Фитинг", [end * 114., side * 51., z], [9., 9., 10.], INK);
                    }
                }
            }
            for i in [-1., 1.] {
                for j in [-1., 1.] {
                    v.block("Стойка", [i * 114., j * 51., 0.], [6., 6., 100.], STEEL);
                }
                v.block("Дверца", [-114., i * 23., 0.], [4., 44., 90.], paint);
                for u in [9., 36.] {
                    v.pipe([-119., i * u, -43.], [-119., i * u, 43.], 2.3, SILVER);
                    for z in [-36., -16., 30.] {
                        v.block("Зажим", [-119., i * u, z], [4., 6., 3.], STEEL);
                    }
                }
            }
            v.block("Марка", [-117., 22., 26.], [1., 14., 10.], WHITE);
            v.block("Пломба", [-117., -24., 18.], [1., 13., 13.], YELLOW)
                .angles
                .z = 45.;
            v.block("Полоса", [68., 50.5, 18.], [38., 1., 4.], WHITE);
            v.block("Полоса", [68., 50.5, 12.], [38., 1., 2.], WHITE);
        });
        let e = self.0.entities.last_mut().unwrap();
        e.pos = origin.into();
        e.angles.y = angle;
    }
    fn bollard(&mut self, x: f32, y: f32) {
        self.group("Отбойник", true, |v| {
            v.block("Пята", [x, y, 2.], [18., 18., 4.], STEEL);
            v.pipe([x, y, 3.], [x, y, 56.], 10., YELLOW);
            for z in [27., 41.] {
                v.pipe([x, y, z], [x, y, z + 7.], 10.3, INK);
            }
            v.pipe([x, y, 56.], [x, y, 58.], 10., STEEL);
        });
    }
    fn lamp(&mut self, p: [f32; 3], color: u32, power: f32) {
        let mut e = Entity::new("Светильник", Kind::Light, p.into());
        e.power = power;
        e.tint = rgb8(color);
        self.0.entities.push(e);
    }
    fn tower(&mut self, x: f32, y: f32, h: f32) {
        self.group("Вытяжная башня", false, |v| {
            v.pipe([x, y, 0.], [x, y, h], 83., WHITE);
            for n in 0..3 {
                let z = h - 60. - n as f32 * 110.;
                v.pipe([x, y, z], [x, y, z + 54.], 84., RED);
                v.pipe([x, y, z - 5.], [x, y, z], 87., STEEL);
            }
            for i in 0..3 {
                let z = h - 9. - i as f32 * 168.;
                v.pipe([x, y, z], [x, y, z + 6.], 99., STEEL);
                v.pipe([x, y, z + 6.], [x, y, z + 9.], 90., SILVER);
            }
        });
    }
    fn cable(&mut self, a: Vec3, b: Vec3, sag: f32) {
        let mut p = a;
        for i in 1..=22 {
            let t = i as f32 / 22.;
            let q = a.lerp(b, t) - Vec3::Z * sag * 4. * t * (1. - t);
            self.pipe(p.to_array(), q.to_array(), 1.5, INK);
            p = q;
        }
    }
}

pub fn demo() -> Scene {
    let mut s = Scene::new("Док 07");
    s.materials.clear();
    for (label, c, style, metal, rough, emission) in [
        ("Бетон / сборный", 0xacab9e, 9, 0., 0.93, 0.),
        ("Сталь / графит", 0x394652, 2, 0.37, 0.49, 0.),
        ("Эмаль / сигнальная", 0xe46a26, 2, 0.06, 0.52, 0.),
        ("Сталь / чёрная", 0x19232b, 2, 0.31, 0.45, 0.),
        ("Сигнальная лента", 0xffffff, 3, 0., 0.74, 0.),
        ("Фарфор", 0xe3e1d3, 2, 0.02, 0.73, 0.),
        ("Стеклопакет", 0x477084, 5, 0.5, 0.16, 0.),
        ("Алюминий", 0x929fa0, 2, 0.58, 0.39, 0.),
        ("Краска / охра", 0xf6ac36, 0, 0.02, 0.67, 0.),
        ("Лампа / белая", 0xffeed0, 0, 0., 0.8, 4.),
        ("Вентиляция", 0x465766, 10, 0.4, 0.58, 0.),
        ("Лампа / бирюза", 0x54f5dc, 0, 0., 0.87, 4.),
        ("Профлист / синий", 0x236488, 4, 0.11, 0.68, 0.),
        ("Профлист / медь", 0xc24c24, 4, 0.13, 0.60, 0.),
        ("Асфальт", 0x454d52, 7, 0., 0.93, 0.),
        ("Ангар / серый", 0x607484, 4, 0.29, 0.55, 0.),
        ("Шахта / киноварь", 0xc34a31, 2, 0.02, 0.73, 0.),
        ("Плита / серая", 0x898d8d, 1, 0., 0.91, 0.),
    ] {
        let mut mat = Material::new(label, c);
        mat.style = style;
        mat.metal = metal;
        mat.roughness = rough;
        mat.emission = emission;
        s.materials.push(mat);
    }
    s.camera = Camera {
        pos: vec3(-485., -250., 143.),
        yaw: 0.,
        pitch: 0.,
        fov: 56.,
    };
    s.camera.look_at(vec3(320., 12., 110.));
    s.sun = vec3(-0.51, 0.64, 0.57).normalize();
    s.haze = 0.000115;
    s.sunlight = 2.65;
    let mut v = Yard(s);
    v.block("Площадка", [0., 0., -20.], [2240., 1750., 40.], CONCRETE);
    v.block("Проезд", [-282., 0., 0.25], [1420., 248., 0.5], GRAVEL)
        .solid = false;
    let mut player = Entity::new("Старт игрока", Kind::Spawn, vec3(-350., -26., 2.));
    player.angles.y = 2.;
    v.0.entities.push(player);
    let gate = v.block("Ворота 07", [421., 0., 96.], [16., 256., 192.], SHUTTER);
    gate.kind = Kind::Door;
    gate.travel = vec3(0., 0., 197.);
    gate.power = 128.;
    gate.properties = vec![("targetname".into(), "gate_07".into())];
    v.block(
        "Северное крыло",
        [461., 351., 212.],
        [130., 446., 424.],
        WALL,
    );
    v.block("Южное крыло", [461., -339., 212.], [130., 422., 424.], WALL);
    v.block(
        "Зал 07 / перемычка",
        [461., 0., 310.],
        [130., 256., 228.],
        WALL,
    );
    v.block("Задняя стенка", [940., 0., 240.], [45., 1550., 480.], STEEL);
    v.block("Потолок ангара", [695., 0., 318.], [450., 770., 24.], INK);
    v.group("Входной портал", true, |v| {
        for side in [-1., 1.] {
            v.block("Стойка", [382., side * 142., 111.], [42., 28., 222.], INK);
            v.block("Акцент", [359., side * 142., 116.], [5., 15., 204.], ORANGE);
            v.block("Накладка", [357., side * 142., 29.], [6., 19., 58.], STRIPE);
            v.block("Индикатор", [355., side * 142., 161.], [6., 5., 47.], CYAN);
            v.block(
                "Стена прохода",
                [696., side * 288., 132.],
                [440., 24., 264.],
                WALL,
            );
        }
        v.block("Перекладина", [382., 0., 213.], [44., 314., 34.], INK);
        v.block("Кант", [358., 0., 216.], [5., 303., 17.], ORANGE);
        v.block("Лента", [357., 0., 200.], [4., 256., 9.], STRIPE);
        v.block("Козырёк", [348., 0., 236.], [108., 352., 8.], STEEL);
        v.block("Край козырька", [294., 0., 236.], [4., 354., 10.], SILVER);
        for y in [-92., 0., 92.] {
            v.block("Плафон", [322., y, 231.], [16., 59., 6.], LIGHT);
        }
    });
    v.group("Знак дока", false, |v| {
        v.block("Панель", [392., -244., 214.], [12., 159., 237.], ORANGE);
        v.label("07", 384., -190., 286., 10.5, WHITE);
        v.label("DOCK", 384., -190., 186., 4.5, INK);
        v.block("Черта", [384., -243., 132.], [1., 110., 5.], INK);
        v.block("Рама", [390., -244., 338.], [18., 164., 8.], STEEL);
    });
    v.group("Остекление ангара", true, |v| {
        v.block("Лента окон", [390., 0., 370.], [15., 1120., 52.], GLASS);
        for z in [341., 399., 425.] {
            v.block("Карниз", [396., 0., z], [33., 1136., 7.], STEEL);
        }
        for i in -4..=4 {
            v.block("Рама", [379., i as f32 * 132., 370.], [9., 6., 57.], STEEL);
        }
        for y in [180., 304., 449., -350., -510.] {
            v.block("Пилон", [384., y, 167.], [24., 14., 334.], SILVER);
        }
        for i in 0..4 {
            v.block(
                "Жалюзи",
                [385., 236., 174. + i as f32 * 34.],
                [14., 87., 31.],
                VENT,
            );
        }
        v.block("Узел", [388., 0., 282.], [19., 330., 65.], SHUTTER);
        for y in [-112., 0., 112.] {
            v.block("Клапан", [377., y, 282.], [7., 96., 46.], VENT);
        }
    });
    v.group("Разметка", false, |v| {
        for k in [-1., 1.] {
            v.block("Край", [-270., 116. * k, 0.6], [1380., 3., 0.2], YELLOW);
            v.block("Линия", [293., 178. * k, 0.6], [4., 111., 0.2], WHITE);
            for i in -6..4 {
                let x = i as f32 * 100.;
                v.block("Парковка", [x, 170. * k, 0.5], [4., 50., 0.2], WHITE);
            }
        }
        for i in -7..4 {
            v.block("Штрих", [i as f32 * 103., 0., 0.7], [49., 4., 0.2], WHITE);
        }
        for i in -5..=5 {
            v.block(
                "Переход",
                [225., 19. * i as f32, 0.7],
                [58., 9., 0.3],
                WHITE,
            );
        }
        v.block("Дренаж", [-105., -120., 0.8], [16., 480., 0.4], VENT);
    });
    for side in [-1., 1.] {
        for x in [178., 328.] {
            v.bollard(x, side * 133.);
        }
    }
    v.container([95., -236., 52.], -10., RUST);
    v.container([247., -421., 52.], 4., BLUE);
    v.container([239., -421., 156.], 1., RUST);
    v.container([760., 139., 52.], 0., BLUE);
    v.container([-410., 230., 52.], -3., BLUE);
    v.block(
        "Цех охлаждения",
        [115., 561., 171.],
        [1060., 226., 342.],
        STEEL,
    );
    v.block(
        "Боковой корпус",
        [-140., -644., 162.],
        [1515., 204., 324.],
        SHUTTER,
    );
    v.block("Галерея", [118., 358., 47.], [550., 183., 94.], WALL);
    v.group("Лестница", true, |v| {
        for i in 0..8 {
            let h = 11.75 * (i + 1) as f32;
            v.block(
                "Ступень",
                [-300. + 19. * i as f32, 342., h * 0.5],
                [19., 121., h],
                CONCRETE,
            );
            v.block(
                "Носок",
                [-309. + 19. * i as f32, 342., h],
                [2., 121., 2.],
                YELLOW,
            );
        }
    });
    v.group("Перила", true, |v| {
        for i in 0..=9 {
            let x = -154. + i as f32 * 59.;
            v.pipe([x, 270., 93.], [x, 270., 141.], 4., YELLOW);
        }
        for z in [116., 141.] {
            v.pipe([-155., 270., z], [380., 270., z], 4., YELLOW);
            v.pipe([-155., 270., z], [-307., 270., z - 94.], 4., YELLOW);
        }
        for y in [272., 404.] {
            v.pipe([-307., y, 0.], [-307., y, 47.], 4., YELLOW);
            v.pipe([-307., y, 47.], [-155., y, 141.], 4., YELLOW);
        }
    });
    v.group("Теплообменник", true, |v| {
        v.block("Окна", [0., 446., 254.], [740., 7., 71.], GLASS);
        for x in [-261., -102., 92., 251.] {
            v.block("Опора", [x, 418., 175.], [22., 61., 350.], STEEL);
            v.block("Усилитель", [x, 385., 215.], [10., 7., 264.], SILVER);
        }
        for z in [158., 195., 316.] {
            v.pipe(
                [-405., 369., z],
                [378., 369., z],
                if z > 300. { 23. } else { 30. },
                if z > 180. { ORANGE } else { SILVER },
            );
            for x in -2..3 {
                let x = x as f32 * 142.;
                v.pipe([x, 369., z], [x + 7., 369., z], 35., STEEL);
            }
        }
        for y in [346., 386.] {
            v.pipe([328., y, 93.], [328., y, 529.], 26., SILVER);
            v.pipe([328., y, 485.], [328., y, 514.], 28., ORANGE);
        }
    });
    v.group("Линии питания", false, |v| {
        for (y, x, z) in [
            (369., 262., 485.),
            (-369., 250., 532.),
            (371., -229., 461.),
            (-445., -255., 560.),
        ] {
            v.pipe([x, y, 92.], [x, y, z], 9., STEEL);
            v.block("Крестовина", [x, y, z - 11.], [63., 7., 6.], INK);
        }
        for n in [-24., 0., 24.] {
            v.cable(
                vec3(262. + n, 369., 477.),
                vec3(250. + n, -369., 524.),
                79. + n * 0.32,
            );
            v.cable(
                vec3(-229. + n, 371., 451.),
                vec3(-255. + n, -445., 550.),
                92. + n * 0.6,
            );
        }
    });
    v.tower(778., 333., 821.);
    v.tower(906., 516., 707.);
    v.tower(1190., -615., 930.);
    for (i, y) in [-676., -223., 140., 720.].into_iter().enumerate() {
        v.block(
            "Силуэт цеха",
            [1300., y, approx_height(i)],
            [390., 360., approx_height(i) * 2.],
            SHUTTER,
        );
    }
    v.lamp([322., 0., 188.], 0xffba6f, 325.);
    v.lamp([618., 0., 174.], 0x72d5ff, 465.);
    v.lamp([-55., 322., 214.], 0x74fff1, 245.);
    v.0.notes
        .push("Демонстрационная сцена   •   E открывает ворота".into());
    v.0
}
fn approx_height(i: usize) -> f32 {
    [299., 230., 275., 347.][i]
}
