use crate::{
    input::{Action, Step},
    session::{Play, Session, pitch, yaw},
};
use anyhow::{Result, ensure};
use rmcp::model::CallToolResult;
use xsource::{
    coast,
    sim::{CoastInput, FIXED_STEP, PlayerInput, Simulation},
    wild::Config,
};

impl Session {
    pub fn step(&mut self, step: Step) -> Result<CallToolResult> {
        ensure!(
            (1..=300).contains(&step.ticks),
            "Один вызов выполняет от 1 до 300 шагов"
        );
        ensure!(
            step.forward.abs() <= 1. && step.right.abs() <= 1.,
            "Движение должно быть в пределах от −1 до 1"
        );
        let yaw = step.yaw_deg.map(yaw).transpose()?;
        let pitch = step.pitch_deg.map(pitch).transpose()?;
        let action = step.action;
        let strong_shove = matches!(action, Action::StrongShove);
        let toggle = matches!(action, Action::ToggleWalk | Action::ToggleRun);
        if toggle {
            ensure!(
                self.motion_lab
                    && self
                        .edit
                        .entities
                        .iter()
                        .any(|e| e.property("xsource_walk_route") == Some("1")),
                "Для управления ходьбой откройте walk"
            );
        } else if strong_shove {
            ensure!(
                self.motion_lab,
                "Сильный толчок доступен на стендах motion и walk"
            );
        } else if !matches!(action, Action::None | Action::Jump | Action::Interact) {
            ensure!(
                Config::from_scene(&self.edit).is_some() || coast::is_beach(&self.edit),
                "Действия с природными объектами доступны в долине и на пляже"
            );
        }
        let fresh = self.play.is_none();
        let game = self.play.get_or_insert_with(|| Play {
            scene: self.edit.clone(),
            sim: Simulation::start(&self.edit),
        });
        let sim = &mut game.sim;
        match action {
            Action::ToggleWalk => sim.toggle_walk(),
            Action::ToggleRun => sim.toggle_run(),
            _ => {}
        }
        if matches!(action, Action::Surge) {
            let wave = sim.coast.as_mut().is_some_and(|c| c.water.trigger_surge())
                || sim.wilderness.as_mut().is_some_and(|w| w.surge());
            if !wave {
                if fresh {
                    self.play = None;
                }
                anyhow::bail!(
                    "Волна недоступна на этом участке. Начните на пляже или у воды в surf или river"
                );
            }
        }
        for tick in 0..step.ticks {
            let first = tick == 0;
            let hand = CoastInput {
                grab: first && matches!(action, Action::Grab),
                scoop: matches!(action, Action::Scoop),
                release: first && matches!(action, Action::Release),
                throw: first && matches!(action, Action::Throw),
                press: matches!(action, Action::Press),
                tap: first && matches!(action, Action::Strike),
                scrape: matches!(action, Action::Scrape),
                push: matches!(action, Action::Push),
                ..Default::default()
            };
            let input = PlayerInput {
                forward: step.forward,
                right: step.right,
                jump: first && matches!(action, Action::Jump),
                interact: first && (strong_shove || matches!(action, Action::Interact)),
                sprint: first && strong_shove,
                yaw: yaw.unwrap_or(sim.yaw),
                pitch: pitch.unwrap_or(sim.pitch),
                coast: hand,
                ..Default::default()
            };
            sim.step(&mut game.scene, input, FIXED_STEP);
        }
        Ok(CallToolResult::structured(self.info()))
    }

    pub fn stop(&mut self) -> Result<CallToolResult> {
        self.play = None;
        Ok(CallToolResult::structured(self.info()))
    }
}
