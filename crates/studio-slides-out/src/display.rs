//! A borderless full-screen window on one chosen monitor (Windows). The same trait is implemented
//! by the Apple and Linux shells with their own windowing; the engine only sees
//! [`PresentationOutput`]. Identify flashes the monitor's number on the screen for a few seconds.

use snapeye_core::MonitorInfo;
use studio_slides::output::{OutputError, PresentationOutput};
use studio_slides::{Color, Frame};
use studio_video::outputs::OutputSurface;
use studio_video::win::WinOutput;

pub struct DisplayOutput {
    win: WinOutput,
    monitor: MonitorInfo,
    last: Option<Frame>,
}

impl DisplayOutput {
    /// Cover `monitor` with a borderless window.
    pub fn open(monitor: &MonitorInfo) -> Result<Self, OutputError> {
        let place = snapeye_platform::studio_win::OutputPlacement {
            x: monitor.rect.x,
            y: monitor.rect.y,
            width: monitor.rect.width,
            height: monitor.rect.height,
            borderless: true,
        };
        let win = WinOutput::open(
            &format!("SnapEye slides: monitor {}", monitor.index + 1),
            place,
        )
        .map_err(|e| OutputError::Failed(e.to_string()))?;
        Ok(DisplayOutput {
            win,
            monitor: monitor.clone(),
            last: None,
        })
    }

    pub fn monitor(&self) -> &MonitorInfo {
        &self.monitor
    }

    pub fn presented(&self) -> u64 {
        self.win.presented()
    }

    fn put(&mut self, f: &Frame) {
        let vf = studio_video::frame::Frame::new(
            f.width,
            f.height,
            f.rgba.clone(),
            studio_core::time::Micros(0),
        );
        self.win.present(&vf);
    }
}

impl PresentationOutput for DisplayOutput {
    fn label(&self) -> String {
        format!(
            "Monitor {} ({}x{}){}",
            self.monitor.index + 1,
            self.monitor.rect.width,
            self.monitor.rect.height,
            if self.monitor.primary { ", main" } else { "" }
        )
    }
    fn size(&self) -> (u32, u32) {
        (self.monitor.rect.width, self.monitor.rect.height)
    }
    fn present(&mut self, frame: &Frame, _seq: u64) -> Result<(), OutputError> {
        self.put(frame);
        self.last = Some(frame.clone());
        Ok(())
    }
    fn identify(&mut self, on: bool) -> Result<(), OutputError> {
        if on {
            let (w, h) = self.size();
            let mut slide = studio_slides::Slide::new("identify");
            slide.background = studio_slides::Background::Solid {
                color: Color::rgb(20, 60, 140),
            };
            let mut tb = studio_slides::TextBox::new(
                studio_slides::Rect::new(0.2, 0.2, 0.6, 0.6),
                vec![studio_slides::Paragraph {
                    runs: vec![
                        studio_slides::Run::new(format!("{}", self.monitor.index + 1)).bold(),
                    ],
                    ..Default::default()
                }],
            );
            tb.autofit = studio_slides::AutoFit::Fill;
            slide.elements.push(studio_slides::Element::Text(tb));
            let (f, _) = studio_slides::render::render_slide(&slide, w, h);
            self.put(&f);
        } else if let Some(f) = self.last.clone() {
            self.put(&f);
        }
        Ok(())
    }
}
