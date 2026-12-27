//! Camera and button recordings for reproducible visual checks. These only
//! return ordinary first-person inputs. No entity IDs, pose edits or stamps.
use crate::sim::{CoastInput, PlayerInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    Lift,
    Roll,
    Pour,
    Coat,
    Fire,
    Douse,
    Soak,
    Hearth,
    Mix,
    Quench,
}

impl std::str::FromStr for Take {
    type Err = String;
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "lift" => Ok(Self::Lift),
            "roll" => Ok(Self::Roll),
            "pour" => Ok(Self::Pour),
            "coat" => Ok(Self::Coat),
            "fire" => Ok(Self::Fire),
            "douse" => Ok(Self::Douse),
            "soak" => Ok(Self::Soak),
            "hearth" => Ok(Self::Hearth),
            "mix" => Ok(Self::Mix),
            "quench" => Ok(Self::Quench),
            _ => Err(format!(
                "Неизвестный опыт «{name}». Доступны lift, roll, pour, coat, fire, douse, soak, hearth, mix, quench"
            )),
        }
    }
}

fn curve(t: u64, path: &[(u64, f32)]) -> f32 {
    for pair in path.windows(2) {
        let [(a, x), (b, y)] = [pair[0], pair[1]];
        if t <= b {
            let u = t.saturating_sub(a) as f32 / (b - a) as f32;
            return x + (y - x) * u * u * (3. - 2. * u);
        }
    }
    path.last().unwrap().1
}

impl Take {
    pub fn check_scene(self, scene: &crate::Scene) -> Result<(), String> {
        if !super::is_beach(scene) {
            return Err("Для повтора нужна сцена берега".into());
        }
        let has = |key: &str| scene.entities.iter().any(|e| e.property(key).is_some());
        if !match self {
            Self::Fire | Self::Douse | Self::Soak => has("xsource_fabric"),
            Self::Hearth | Self::Quench => has("xsource_timber"),
            Self::Mix => has("xsource_fabric") && has("xsource_liquid"),
            _ => true,
        } {
            return Err("Для этого опыта нужна мастерская у воды. Используйте --camp".into());
        }
        Ok(())
    }

    pub fn ticks(self) -> u64 {
        match self {
            Self::Fire | Self::Douse => 650,
            Self::Hearth => 820,
            Self::Mix => 574,
            Self::Quench => 826,
            Self::Soak => 410,
            Self::Lift => 380,
            Self::Roll => 394,
            Self::Pour | Self::Coat => 253,
        }
    }

    pub fn input(self, t: u64) -> PlayerInput {
        match self {
            Self::Mix => PlayerInput {
                yaw: curve(
                    t,
                    &[
                        (0, 90.),
                        (32, 124.47),
                        (57, 124.47),
                        (104, 111.93),
                        (298, 111.93),
                        (338, 96.77),
                        (366, 96.77),
                        (405, 76.4),
                        (518, 76.4),
                        (574, 92.),
                    ],
                ),
                pitch: curve(
                    t,
                    &[
                        (0, 19.),
                        (32, 36.33),
                        (57, 36.33),
                        (104, 39.47),
                        (298, 39.47),
                        (338, 41.43),
                        (366, 41.43),
                        (405, 21.5),
                        (518, 21.5),
                        (574, 19.),
                    ],
                ),
                coast: CoastInput {
                    sample: t == 45 || t == 350,
                    hose: (108..280).contains(&t) || (410..509).contains(&t),
                    wind: t == 519,
                    ..Default::default()
                },
                ..Default::default()
            },
            Self::Quench => PlayerInput {
                yaw: curve(
                    t,
                    &[
                        (0, 90.),
                        (32, 65.4),
                        (237, 65.4),
                        (341, 87.),
                        (500, 80.),
                        (655, 62.),
                        (826, 77.),
                    ],
                ),
                pitch: curve(
                    t,
                    &[
                        (0, 19.),
                        (32, 36.),
                        (247, 36.),
                        (339, 17.),
                        (442, 22.),
                        (571, 37.),
                        (691, 45.),
                        (826, 27.),
                    ],
                ),
                coast: CoastInput {
                    heat: (39..243).contains(&t),
                    surge: t == 7,
                    ..Default::default()
                },
                ..Default::default()
            },
            Self::Fire | Self::Douse | Self::Soak | Self::Hearth => {
                let timber = self == Self::Hearth;
                let wet = self == Self::Soak;
                let (yaw, pitch) = if timber {
                    (65.4, 36.)
                } else if wet {
                    (103.8, 19.5)
                } else {
                    (76.4, 21.5)
                };
                PlayerInput {
                    yaw: curve(
                        t,
                        &[
                            (0, 90.),
                            (32, yaw),
                            (207, yaw),
                            (311, yaw + 3.1),
                            (420, yaw - 2.),
                        ],
                    ),
                    pitch: curve(
                        t,
                        &[
                            (0, 19.),
                            (32, pitch),
                            (202, pitch),
                            (285, pitch - 4.),
                            (370, pitch - 2.),
                        ],
                    ),
                    coast: CoastInput {
                        heat: if timber {
                            (39..243).contains(&t)
                        } else if wet {
                            (177..227).contains(&t)
                        } else {
                            (39..89).contains(&t)
                        },
                        hose: if wet {
                            (38..145).contains(&t)
                        } else {
                            self == Self::Douse && (119..336).contains(&t)
                        },
                        wind: wet && t == 240,
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }
            Self::Pour | Self::Coat => {
                let stone = self == Self::Coat;
                let end = if stone { 60.9 } else { -8. };
                let dip = if stone { 34.9 } else { 49. };
                PlayerInput {
                    yaw: curve(t, &[(0, -46.), (55, -46.), (113, end), (225, end)]),
                    pitch: curve(t, &[(0, 40.), (22, 51.), (55, 51.), (113, dip)]),
                    coast: CoastInput {
                        scoop: (26..49).contains(&t),
                        press: (122..216).contains(&t),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }
            Self::Lift => PlayerInput {
                yaw: curve(
                    t,
                    &[
                        (0, 31.5),
                        (30, 12.9),
                        (92, 12.9),
                        (169, 94.),
                        (193, 94.),
                        (266, 12.9),
                    ],
                ),
                pitch: curve(
                    t,
                    &[
                        (0, 14.5),
                        (30, 23.),
                        (61, 23.),
                        (101, -3.),
                        (166, 4.),
                        (211, 28.),
                        (266, 31.),
                        (321, 43.),
                    ],
                ),
                interact: t == 34 || t == 181,
                forward: if (270..305).contains(&t) { 1. } else { 0. },
                coast: CoastInput {
                    strong: t == 61,
                    spin: (108..150).contains(&t),
                    ..Default::default()
                },
                ..Default::default()
            },
            Self::Roll => PlayerInput {
                yaw: curve(
                    t,
                    &[(0, 12.9), (73, 12.9), (184, -47.), (230, -51.), (288, -11.)],
                ),
                pitch: curve(
                    t,
                    &[
                        (0, 23.),
                        (32, 23.),
                        (91, 36.),
                        (186, 38.),
                        (220, 3.),
                        (274, 28.),
                        (320, 42.),
                    ],
                ),
                interact: t == 24 || t == 235,
                forward: if (286..315).contains(&t) { 1. } else { 0. },
                coast: CoastInput {
                    strong: t == 24,
                    spin: (68..194).contains(&t),
                    ..Default::default()
                },
                ..Default::default()
            },
        }
    }
}
