use openperipherals::{discovery, hid::gear};
fn main() {
    if std::env::args().any(|arg| arg == "--test-g733-key") {
        use std::{sync::mpsc::channel, time::Duration};
        let (tx, rx) = channel();
        let worker = gear::Worker::start(gear::HEADSET.into(), true, None, move |e| {
            let _ = tx.send(e);
        });
        while let Ok(event) = rx.recv_timeout(Duration::from_secs(45)) {
            match event {
                gear::Event::Listening(true) => println!("Listening"),
                gear::Event::Pressed(n) => {
                    println!("G{n} pressed");
                    break;
                }
                gear::Event::Error(e) | gear::Event::Offline(e) => {
                    println!("{e}");
                    break;
                }
                _ => {}
            }
        }
        drop(worker);
        println!("Test ended");
        return;
    }
    let mut ids = vec![gear::HEADSET.to_string()];
    ids.extend(
        discovery::inputs()
            .unwrap()
            .into_iter()
            .filter(|d| d.kind == "Mouse" && d.name.to_uppercase().contains("G502"))
            .map(|d| d.id),
    );
    for id in ids {
        match gear::connect(&id) {
            Ok((_, s)) => println!(
                "{} {} DPI {}..{} {} Hz {:?} {} buttons {}",
                s.name,
                s.dpi,
                s.steps.first().unwrap_or(&0),
                s.steps.last().unwrap_or(&0),
                s.hz,
                s.rates,
                s.count,
                s.battery
            ),
            Err(e) => println!("{e}"),
        }
    }
}
