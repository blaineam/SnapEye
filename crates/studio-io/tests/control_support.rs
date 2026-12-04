use std::sync::{Arc, Mutex};
use studio_audio::{Bus, Channel, Mixer};
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::Studio;
use studio_io::surface::{CompositeSurface, SurfaceController};

pub fn controller() -> (SurfaceController, Arc<Mutex<CompositeSurface>>) {
    let mut p = Project::new("Test");
    for (id, scene) in [("cam1", "wide"), ("cam2", "speaker"), ("cam3", "standby")] {
        p.sources.push(Source {
            id: id.into(),
            name: id.into(),
            kind: SourceKind::Camera { device: id.into() },
        });
        p.scenes.push(Scene {
            id: scene.into(),
            name: scene.to_uppercase(),
            layers: vec![Layer::full(id)],
        });
    }
    let mixer = Mixer::new(
        48000,
        vec![Channel::new("podium", "Podium", "main")],
        vec![Bus::new("main", "Main")],
    );
    let surface = Arc::new(Mutex::new(
        CompositeSurface::new().with(Studio::new(p)).with(mixer),
    ));
    let ctl = SurfaceController::new(surface.clone(), || 1_000_000);
    (ctl, surface)
}
