//! Exercise the real egui layout, command history and GPU viewport without
//! creating a native window, grabbing the desktop pointer or opening audio.
use super::*;
use eframe::{
    App,
    egui::{Context, Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2},
};

struct Session {
    ctx: Context,
    app: StudioApp,
    frame: eframe::Frame,
    time: f64,
}

impl Session {
    fn new(scene: Scene) -> Self {
        let ctx = Context::default();
        let mut cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let (cfg, ngx) = crate::graphics_device::configuration().unwrap();
        let egui_wgpu::WgpuSetup::Existing(backend) = &cfg.wgpu_setup else {
            unreachable!()
        };
        cc.wgpu_render_state = Some(
            pollster::block_on(egui_wgpu::RenderState::create(
                &cfg,
                &backend.instance,
                None,
                Default::default(),
            ))
            .unwrap(),
        );
        let app = StudioApp::new(&cc, scene, &Args::default(), ngx).unwrap();
        let mut this = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.,
        };
        this.tick(vec![]);
        this.tick(vec![]);
        this
    }

    fn tick(&mut self, events: Vec<Event>) {
        self.time += 1. / 60.;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1200., 720.))),
            events,
            time: Some(self.time),
            focused: true,
            ..Default::default()
        };
        let _ = self
            .ctx
            .run_ui(input, |ui| self.app.ui(ui, &mut self.frame));
    }

    fn key(&mut self, key: Key, command: bool) {
        let modifiers = Modifiers {
            command,
            ctrl: command,
            ..Default::default()
        };
        let event = |pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        self.tick(vec![event(true), event(false)]);
    }
    fn pointer(&mut self, x: f32, y: f32, pressed: bool) {
        let pos = pos2(x, y);
        self.tick(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
    fn click(&mut self, x: f32, y: f32) {
        self.pointer(x, y, true);
        self.pointer(x, y, false);
    }
    fn play_once(&mut self) {
        // Use the existing capture guard to avoid creating an audio sink.
        self.app.ui_capture = Some(PathBuf::new());
        self.app.capture_sent = true;
        self.key(Key::F5, false);
        assert!(self.app.playing && self.app.sim.is_some());
        self.app.ui_capture = None;
        self.key(Key::Tab, false);
        assert!(self.app.play_tools);
        self.key(Key::Escape, false);
        assert!(!self.app.playing && !self.app.play_tools && self.app.sim.is_none());
    }
}

#[test]
#[ignore = "Requires a graphics adapter. Run with --ignored and --test-threads=1."]
fn studio_edit_round_trip() {
    let map = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/test_chamber.vmf");
    let mut s = Session::new(import::load(&map, &[]).unwrap());
    assert_eq!(s.app.scene.entities[5].pos.z, 96.);
    s.click(70., 359.);
    assert_eq!(s.app.selected, Some(5));
    s.pointer(330., 289., true);
    s.tick(vec![Event::PointerMoved(pos2(330., 256.))]);
    s.pointer(330., 225., false);
    let pos = s.app.scene.entities[5].pos;
    assert_eq!(pos.z, 160.);
    assert!(s.app.history.is_dirty());
    s.key(Key::Z, true);
    assert_eq!(s.app.scene.entities[5].pos.z, 96.);
    assert!(!s.app.history.is_dirty());
    s.key(Key::Y, true);
    assert_eq!(s.app.scene.entities[5].pos, pos);

    let dir = std::env::temp_dir().join(format!("xsource-studio-session-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let copy = dir.join("copy.xscene");
    s.app.scene_path = Some(copy.clone());
    s.key(Key::S, true);
    assert!(!s.app.history.is_dirty());
    s.app.set_scene(Scene::empty_level(), None);
    s.app.open_path(&copy);
    assert_eq!(s.app.scene.entities[5].pos, pos);
    s.app.options.grid = true;
    s.play_once();
    assert!(s.app.options.grid);
    assert_eq!(s.app.scene.entities[5].pos, pos);
    std::fs::remove_file(copy).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
#[ignore = "Builds a 1 km valley on the graphics adapter."]
fn studio_map_and_weather() {
    use xsource::{
        sim::Weather,
        wild::{Config, Landmark},
    };
    let config = Config {
        span: 1024,
        ..Default::default()
    };
    let scene = config.scene(Landmark::Ridge).unwrap();
    let mut s = Session::new(scene);
    let spawn = s.app.scene.entities[1].pos;
    let cam = s.app.scene.camera.pos;
    s.click(63., 250.);
    assert!(cam.distance(s.app.scene.camera.pos) > 100.);
    assert_eq!(s.app.scene.entities[1].pos, spawn);
    assert!(!s.app.history.is_dirty());
    s.click(994., 181.);
    assert_eq!(Weather::from_scene(&s.app.scene), Weather::Rain);
    s.key(Key::Z, true);
    assert_eq!(Weather::from_scene(&s.app.scene), Weather::Clear);
    s.key(Key::Y, true);
    assert_eq!(Weather::from_scene(&s.app.scene), Weather::Rain);
    s.play_once();
    assert_eq!(s.app.scene.entities[1].pos, spawn);
    assert_eq!(Weather::from_scene(&s.app.scene), Weather::Rain);
}
