//! How smooth it is, for development only. With OPENPERIPHERALS_FRAMES=file the window goes
//! through all devices and their pages by itself and writes down how long everything took.
use super::with;
use crate::MainWindow;
use slint::{ComponentHandle, RenderingState, Timer};
use std::{cell::RefCell, io::Write, rc::Rc, time::{Duration, Instant}};

#[derive(Default)]
struct Log {
    /// What was chosen last.
    name: String,
    since: Option<Instant>,
    begun: Option<Instant>,
    ended: Option<Instant>,
    /// Drawing, and from the end of one picture to the end of the next.
    draw: Vec<f32>,
    gaps: Vec<f32>,
    work: Vec<(f32, &'static str)>,
    out: Vec<String>,
}
thread_local!(static LOG: RefCell<Log> = RefCell::default());

pub struct Span(&'static str, Instant);
pub fn span(name: &'static str) -> Span {
    Span(name, Instant::now())
}
impl Drop for Span {
    fn drop(&mut self) {
        let ms = self.1.elapsed().as_secs_f32() * 1000.;
        if ms > 1. {
            LOG.with(|l| l.borrow_mut().work.push((ms, self.0)));
        }
    }
}

impl Log {
    fn next(&mut self, name: String) {
        if !self.name.is_empty() {
            let of = |v: &[f32], p: f32| { let mut v = v.to_vec(); v.sort_by(f32::total_cmp); v.get(((v.len() as f32 - 1.) * p) as usize).copied().unwrap_or(0.) };
            self.work.sort_by(|a, b| b.0.total_cmp(&a.0));
            let work: Vec<String> = self.work.iter().take(3).map(|(ms, n)| format!("{n} {ms:.0}")).collect();
            self.out.push(format!("{:32} frames {:3}  draw mid {:5.1} worst {:5.1}  gap mid {:5.1} worst {:6.1}  over 25 ms: {:2}  work: {}", self.name, self.draw.len(), of(&self.draw, 0.5), of(&self.draw, 1.), of(&self.gaps, 0.5), of(&self.gaps, 1.), self.gaps.iter().filter(|g| **g > 25.).count(), work.join(", ")));
        }
        self.name = name;
        self.since = Some(Instant::now());
        self.ended = self.since;
        (self.draw, self.gaps, self.work) = Default::default();
    }
}

pub fn start(ui: &MainWindow) {
    let Some(file) = std::env::var_os("OPENPERIPHERALS_FRAMES") else { return };
    let _ = ui.window().set_rendering_notifier(|state, _| {
        LOG.with(|l| {
            let mut l = l.borrow_mut();
            let now = Instant::now();
            // Only while things move after a choice.
            if l.since.is_none_or(|t| now - t > Duration::from_millis(700)) {
                return;
            }
            match state {
                RenderingState::BeforeRendering => l.begun = Some(now),
                RenderingState::AfterRendering => {
                    if let Some(b) = l.begun.take() {
                        l.draw.push((now - b).as_secs_f32() * 1000.);
                    }
                    if let Some(e) = l.ended.replace(now) {
                        l.gaps.push((now - e).as_secs_f32() * 1000.);
                    }
                }
                _ => {}
            }
        });
    });
    let (weak, step) = (ui.as_weak(), Rc::new(RefCell::new(0usize)));
    let timer = Box::leak(Box::new(Timer::default()));
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(1100), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut n = step.borrow_mut();
        *n += 1;
        // Every second time the menu is opened, as a person does.
        if n.is_multiple_of(2) {
            if *n >= 6 {
                LOG.with(|l| l.borrow_mut().next("   menu".into()));
                ui.global::<crate::App>().set_sheet("peripherals".into());
                with(|s| s.set_timer(super::FRAME));
            }
            return;
        }
        let n = *n / 2 + 3;
        // The start has its own work to do.
        if n < 6 {
            return;
        }
        let names = ui.invoke_places();
        let at = n - 6;
        let all = slint::Model::row_count(&names);
        if at >= all {
            LOG.with(|l| l.borrow_mut().next(String::new()));
            let text = LOG.with(|l| l.borrow().out.join("\n"));
            let _ = std::fs::File::create(&file).and_then(|mut f| writeln!(f, "{text}"));
            std::process::exit(0);
        }
        let name = slint::Model::row_data(&names, at % all).unwrap_or_default();
        LOG.with(|l| l.borrow_mut().next(format!("{} {name}", at / all + 1)));
        let _s = span("choosing");
        ui.invoke_go_to_place(name);
        with(|s| s.set_timer(super::FRAME));
    });
}
