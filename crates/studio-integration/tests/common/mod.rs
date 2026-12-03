use studio_auto::director::Camera;
use studio_auto::DirectorConfig;
use studio_core::project::Project;
use studio_core::scene::{Layer, Scene, Source, SourceKind};
use studio_core::time::Fps;

pub const W: u32 = 160;
pub const H: u32 = 90;

/// Two cameras, a wide shot and a standby slate, each scene one full-frame source.
pub fn project() -> Project {
    let mut p = Project::new("Integration");
    p.canvas.width = W;
    p.canvas.height = H;
    p.fps = Fps::F25;
    for (src, scene) in [
        ("c1", "cam1"),
        ("c2", "cam2"),
        ("cw", "wide"),
        ("cs", "standby"),
    ] {
        p.sources.push(Source {
            id: src.into(),
            name: src.into(),
            kind: SourceKind::Camera { device: src.into() },
        });
        p.scenes.push(Scene {
            id: scene.into(),
            name: scene.into(),
            layers: vec![Layer::full(src)],
        });
    }
    p
}

#[allow(dead_code)]
pub fn director() -> DirectorConfig {
    DirectorConfig::new(
        vec![
            Camera {
                scene: "cam1".into(),
                mic: "m1".into(),
            },
            Camera {
                scene: "cam2".into(),
                mic: "m2".into(),
            },
        ],
        "wide",
    )
}
