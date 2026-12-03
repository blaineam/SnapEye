//! A stand-in presentation server for the browser tests: serves a three-slide show on the browser
//! output, prints `PORT=<n>`, and reads commands (`next`, `prev`, `black`, `unblack`, `clear`) from
//! stdin. Usage: demo_server TOKEN [PORT]

use std::io::BufRead;

use studio_slides::output::{Feed, OutputHub};
use studio_slides::show::{Action, Show};
use studio_slides::*;
use studio_slides_out::browser::BrowserServer;

fn slide(id: &str, text: &str, bg: Color) -> Slide {
    let mut s = Slide::new(id);
    s.background = Background::Solid { color: bg };
    let mut tb = TextBox::new(
        Rect::new(0.1, 0.3, 0.8, 0.4),
        vec![Paragraph {
            runs: vec![Run::new(text).sized(0.2).bold()],
            ..Default::default()
        }],
    );
    tb.autofit = AutoFit::Fill;
    s.elements.push(Element::Text(tb));
    s.notes = format!("notes for {text}");
    s
}

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("token");
    let port: u16 = args.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let srv = BrowserServer::start_on(([127, 0, 0, 1], port).into(), &token).expect("listen");
    let mut hub = OutputHub::default();
    hub.add("main", Feed::Main, Box::new(srv.output("main", (640, 360))));
    hub.add(
        "stage",
        Feed::Stage(Default::default()),
        Box::new(srv.output("stage", (640, 360))),
    );
    let mut show = Show::from_slides(vec![
        slide("a", "ONE", Color::rgb(200, 0, 0)),
        slide("b", "TWO", Color::rgb(0, 160, 0)),
        slide("c", "THREE", Color::rgb(0, 0, 200)),
    ]);
    show.apply(&Action::Next);
    hub.publish(&show.snapshot(), 0);
    println!("PORT={}", srv.port());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let a = match line.trim() {
            "next" => Action::Next,
            "prev" => Action::Prev,
            "black" => Action::Black { on: true },
            "unblack" => Action::Black { on: false },
            "clear" => Action::ClearAll,
            _ => continue,
        };
        show.apply(&a);
        hub.publish(&show.snapshot(), 0);
        println!("DONE {}", line.trim());
    }
}
