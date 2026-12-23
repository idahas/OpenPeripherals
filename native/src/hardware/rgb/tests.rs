use super::{
    drivers::{Family, HyperX, Steel, claim, open},
    *,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// Gives prepared answers and keeps what was sent.
#[derive(Default, Clone)]
struct Fake {
    product: u16,
    descriptor: Vec<u8>,
    answers: Arc<Mutex<VecDeque<Vec<u8>>>>,
    features: Arc<Mutex<VecDeque<Vec<u8>>>>,
    waiting: Arc<Mutex<VecDeque<Vec<u8>>>>,
    sent: Arc<Mutex<Vec<Vec<u8>>>>,
    broken: Arc<Mutex<bool>>,
}
impl Fake {
    fn new(answers: &[&[u8]], features: &[&[u8]]) -> Fake {
        let list = |a: &[&[u8]], n: usize| {
            Arc::new(Mutex::new(a.iter().map(|a| [a, &vec![0; n.saturating_sub(a.len())][..]].concat()).collect()))
        };
        Fake { answers: list(answers, 64), features: list(features, 64), ..Fake::default() }
    }
    fn send(&self, data: &[u8]) -> Result<()> {
        self.sent.lock().unwrap().push(data.to_vec());
        if *self.broken.lock().unwrap() { Err("gone".into()) } else { Ok(()) }
    }
}
impl Port for Fake {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        // An answer comes only after a question.
        self.waiting.lock().unwrap().extend(self.answers.lock().unwrap().pop_front());
        self.send(data)
    }
    fn feature(&mut self, data: &[u8]) -> Result<()> {
        self.send(data)
    }
    fn read(&mut self, _: Duration) -> Result<Vec<u8>> {
        Ok(self.waiting.lock().unwrap().pop_front().unwrap_or_default())
    }
    fn get_feature(&mut self, _: u8, _: usize) -> Result<Vec<u8>> {
        self.features.lock().unwrap().pop_front().ok_or("nothing".into())
    }
    fn descriptor(&mut self) -> Result<Vec<u8>> {
        Ok(self.descriptor.clone())
    }
    fn product(&self) -> u16 {
        self.product
    }
}

fn info(vendor: u16, product: u16, interface: i32, page: u16, usage: u16) -> Info {
    let path = format!(r"\\?\HID#VID_{vendor:04X}&PID_{product:04X}&MI_{interface:02}&Col{usage:02}#7&abc&0&{interface:04}#{{4d}}");
    Info { vendor, product, interface, page, usage, name: "Thing".into(), path: CString::new(path).unwrap() }
}
fn bytes(s: &[Step]) -> Vec<Vec<u8>> {
    s.iter()
        .filter_map(|s| match s {
            Step::Write(d) | Step::Feature(d) | Step::Ask(d, _) => Some(d.clone()),
            Step::Pause(_) => None,
        })
        .collect()
}
fn razer(product: u16) -> Box<dyn Driver> {
    let m = razer::MODELS.iter().find(|m| m.0 == product).unwrap();
    open(Family::Razer(m), &mut Fake::new(&[], &[&[0, 2, 0, 0, 0, 0, 2, 0, 0x81]])).unwrap()
}
const RED: Light = Light { color: [255, 0, 0], effect: Effect::Solid, brightness: 100, period_ms: 4000 };

#[test]
fn razer_reports_carry_colours_and_a_checksum() {
    // DeathAdder V2: extended layout, two lights.
    let f = bytes(&razer(0x84).frame(&[[1, 2, 3], [4, 5, 6]]));
    assert_eq!(f[0][..20], [0, 0, 0x1f, 0, 0, 0, 11, 0x0f, 3, 0, 0, 0, 0, 1, 1, 2, 3, 4, 5, 6]);
    assert_eq!(f[1][..12], [0, 0, 0x1f, 0, 0, 0, 12, 0x0f, 2, 0, 0, 8]);
    for p in &f {
        assert_eq!((p.len(), p[3..90].iter().fold(0, |a, b| a ^ b)), (91, 0));
    }
}
#[test]
fn every_razer_model_fits_its_reports() {
    for m in razer::MODELS {
        let d = razer(m.0);
        assert!(d.leds() > 0, "{}", m.1);
        for p in bytes(&d.frame(&vec![[9; 3]; d.leds()])) {
            // No more than the arguments a report has room for, and none after them.
            assert!(p[6] <= 80 && p.len() == 91, "{}", m.1);
            // The linear ones always say 50, also the Diamondback with its longer row.
            assert!(m.2 == razer::Layout::Lin || p[9 + p[6] as usize..89].iter().all(|b| *b == 0), "{}", m.1);
        }
    }
}
#[test]
fn a_razer_mouse_that_is_off_is_not_listed() {
    let m = &razer::MODELS[0];
    assert!(open(Family::Razer(m), &mut Fake::new(&[], &[&[0, 4, 0, 0, 0, 0, 2, 0, 0x81]])).is_err());
}
#[test]
fn devices_are_known_by_the_right_door() {
    assert!(matches!(claim(&info(0x1532, 0x84, 0, 1, 2)), Some((Family::Razer(_), n)) if n == "Razer DeathAdder V2"));
    assert_eq!(claim(&info(0x1532, 0x84, 1, 1, 6)), None);
    assert_eq!(claim(&info(0x1038, 0x1824, 3, 0xffc0, 1)).unwrap().0, Family::Steel(Steel::Rival3));
    assert_eq!(claim(&info(0x1038, 0x1824, 0, 1, 2)), None);
    assert_eq!(claim(&info(0x048d, 0x5702, 0, 0xff89, 0xcc)).unwrap().0, Family::Fusion);
    assert_eq!(claim(&info(0x048d, 0x5702, 0, 0xff89, 0x10)), None);
    assert_eq!(claim(&info(0x1234, 1, 0, 0x59, 1)).unwrap(), (Family::LampArray, "Thing".into()));
    // They have pages of their own.
    assert_eq!(claim(&info(0x2e3c, 0xc368, 1, 0xff60, 0x61)), None);
    assert_eq!(claim(&info(0x046d, 0x0ad5, 3, 0xff43, 0x0702)), None);
    assert_eq!(claim(&info(0x046d, 0x0afe, 3, 0xff43, 0x0202)), None);
    assert!(claim(&info(0x046d, 0xc33f, 1, 0xff43, 0x0602)).is_some());
    // An ordinary mouse, keyboard or sound card.
    assert_eq!(claim(&info(0x1234, 1, 0, 1, 2)), None);
    assert_eq!(claim(&info(0x0b05, 0x1234, 0, 0xff00, 1)), None);
}
#[test]
fn one_entry_for_each_device() {
    let mut twin = info(0x1b1c, 0x0c0b, 0, 0xffc0, 1);
    twin.path = CString::new(r"\\?\HID#VID_1B1C&PID_0C0B#7&other&0&0000#{4d}").unwrap();
    let list = [info(0x1b1c, 0x0c0b, 0, 0xffc0, 1), info(0x1b1c, 0x0c0b, 0, 0xffc0, 2), twin, info(0x1532, 0x84, 0, 1, 2), info(0x1532, 0x84, 3, 0x59, 1)];
    let found = candidates(&list);
    assert_eq!(found.iter().filter(|f| f.2.vendor == 0x1b1c).count(), 2);
    // The driver for the model goes before the open standard.
    assert_eq!(found.iter().filter(|f| f.2.vendor == 0x1532).count(), 1);
}
#[test]
fn steelseries_and_hyperx() {
    let f = bytes(&Steel::Rival3.frame(&[[1, 2, 3]; 4]));
    assert_eq!((f.len(), &f[0][..], &f[4][..]), (5, &[0, 5, 0, 1, 1, 2, 3, 100][..], &[0, 6, 0, 4][..]));
    let air = Steel::Aerox { zones: 3, air: true };
    assert_eq!(bytes(&air.frame(&[[1, 2, 3]; 3]))[2][..7], [0, 0x61, 1, 2, 1, 2, 3]);
    let apex = Steel::Apex { direct: 0x3a, init: false, end: 0x3b };
    let f = bytes(&apex.frame(&vec![[7; 3]; apex.leds()]));
    assert_eq!((apex.leds(), f[0].len(), &f[0][..7]), (112, 643, &[0, 0x3a, 112, 4, 7, 7, 7][..]));
    let f = bytes(&HyperX::Origins.frame(&[[1, 2, 3]; 144]));
    assert_eq!((f.len(), f[0][9], &f[1][..6]), (10, 9, &[0, 0x81, 1, 2, 3, 0x81][..]));
    let f = bytes(&HyperX::OriginsCore.frame(&[[1, 2, 3]; 94]));
    assert_eq!((f.len(), &f[0][..6], f[6][4]), (7, &[0, 0xa2, 0, 0, 60, 2][..], 20));
}
#[test]
fn every_fixed_device_can_draw() {
    let steel = [Steel::Rival100, Steel::Rival300, Steel::Rival3, Steel::Rival310, Steel::Rival5, Steel::Aerox3, Steel::Aerox5, Steel::Qck];
    let hyper = [HyperX::Haste, HyperX::FpsPro, HyperX::Surge, HyperX::Origins, HyperX::OriginsCore, HyperX::Quadcast, HyperX::Mat];
    let all = steel.into_iter().map(|s| Box::new(s) as Box<dyn Driver>).chain(hyper.into_iter().map(|h| Box::new(h) as Box<dyn Driver>));
    for d in all {
        assert!(!d.frame(&vec![[1, 2, 3]; d.leds()]).is_empty());
        d.begin();
        d.end();
    }
}
#[test]
fn corsair_gets_each_colour_apart() {
    let d = open(Family::CorsairNode(2), &mut Fake::new(&[&[0, 1]], &[])).unwrap();
    let f = bytes(&d.frame(&vec![[1, 2, 3]; d.leds()]));
    // 204 lights are five parts of three colours, twice, and the word to show them.
    assert_eq!(f.len(), 31);
    assert_eq!(f[1][..8], [0, 0x32, 0, 0, 50, 1, 2, 2]);
    assert_eq!(f[14][..7], [0, 0x32, 0, 200, 4, 2, 3]);
    assert_eq!(f[30][..3], [0, 0x33, 0xff]);
    // Never a command for a fan.
    assert!(f.iter().chain(&bytes(&d.begin())).chain(&bytes(&d.end())).all(|p| matches!(p[1], 0x32 | 0x33 | 0x38)));
}
#[test]
fn asus_board_with_two_connectors() {
    let mut config = vec![0xec, 0x30, 0, 0];
    config.resize(65, 0);
    (config[4 + 2], config[4 + 0x1b]) = (2, 3);
    let mut port = Fake::new(&[&config], &[]);
    let d = open(Family::Aura { board: true }, &mut port).unwrap();
    assert_eq!((d.leds(), d.begin().len()), (120, 5));
    let f = bytes(&d.frame(&[[1, 2, 3]; 120]));
    assert_eq!(f[0][..8], [0xec, 0x40, 0x84, 0, 3, 1, 2, 3]);
    assert_eq!((f.len(), &f[1][..5], &f[6][..5], &f[12][..5]), (13, &[0xec, 0x40, 0, 0, 20][..], &[0xec, 0x40, 0x80, 100, 20][..], &[0xec, 0x40, 0x81, 100, 20][..]));
}
#[test]
fn gigabyte_and_asrock() {
    let mut port = Fake::new(&[], &[&[0xcc, 1]]);
    port.product = 0x5702;
    let d = open(Family::Fusion, &mut port).unwrap();
    let f = bytes(&d.frame(&[[1, 2, 3]]));
    assert_eq!((f[0].len(), &f[0][..6]), (64, &[0xcc, 0x20, 0xff, 0, 0, 0][..]));
    assert_eq!((f[0][11], f[0][12], &f[0][14..17], &f[1][..4]), (1, 255, &[3, 2, 1][..], &[0xcc, 0x28, 0xff, 0][..]));
    // 0x5e would store it for good.
    assert!([d.begin(), d.end()].iter().flat_map(|s| bytes(s)).all(|p| p[1] != 0x5e));

    let sizes = [0, 0, 0, 0, 5, 0x1e, 9, 1, 1, 1, 1, 1];
    let d = open(Family::Polychrome, &mut Fake::new(&[&sizes, &[0, 0, 0, 0, 4], &[0, 0, 0, 0, 0b111]], &[])).unwrap();
    let f = bytes(&d.frame(&[[1, 2, 3]; 2]));
    assert_eq!((&f[0][..8], &f[1][..8]), (&[0, 0x10, 0, 0, 1, 2, 1, 3][..], &[0, 0x10, 0, 2, 1, 1, 2, 3][..]));
}
#[test]
fn nzxt_counts_its_fans() {
    let mut r = vec![0x21, 3];
    r.resize(64, 0);
    (r[0x0f], r[0x10], r[0x15]) = (0x13, 0x13, 0);
    // Something else comes first.
    let d = open(Family::Nzxt { channels: 2, plus: false }, &mut Fake::new(&[&[0x67, 2]], &[])).err();
    assert_eq!(d.unwrap(), "No answer");
    let d = open(Family::Nzxt { channels: 2, plus: false }, &mut Fake::new(&[&r], &[])).unwrap();
    let f = bytes(&d.frame(&[[1, 2, 3]; 36]));
    assert_eq!((d.leds(), f.len()), (36, 3));
    assert_eq!((&f[0][..7], &f[1][..4], &f[2][..3]), (&[0x22, 0x10, 1, 0, 2, 1, 3][..], &[0x22, 0x11, 1, 0][..], &[0x22, 0xa0, 1][..]));
}
#[test]
fn via_puts_back_what_was_there() {
    let answers: [&[u8]; 4] = [&[1, 0, 12], &[8, 3, 1, 90], &[8, 3, 2, 14], &[8, 3, 4, 33, 44]];
    let d = open(Family::Via, &mut Fake::new(&answers, &[])).unwrap();
    assert_eq!(bytes(&d.frame(&[[0, 0, 255]]))[0][..6], [0, 7, 3, 4, 171, 255]);
    let back: Vec<_> = bytes(&d.end()).iter().map(|p| p[..6].to_vec()).collect();
    assert_eq!(back, [[0, 7, 3, 1, 90, 0], [0, 7, 3, 2, 14, 0], [0, 7, 3, 4, 33, 44]]);
    // Without lights the keyboard says so.
    let none: [&[u8]; 7] = [&[1, 0, 12], &[0xff], &[0xff], &[0xff], &[0xff], &[0xff], &[0xff]];
    assert!(open(Family::Via, &mut Fake::new(&none, &[])).is_err());
}
#[test]
fn the_open_standard() {
    // Lighting page, a collection for the array, and in it attributes 1, pictures 5 and control 7.
    let descriptor = [5, 0x59, 9, 1, 0xa1, 1, 0x85, 1, 9, 2, 0xa1, 2, 0xc0, 9, 2, 0xa1, 2, 0x85, 1, 0xc0, 9, 0x50, 0xa1, 2, 0x85, 5, 0xc0, 9, 0x70, 0xa1, 2, 0x85, 7, 0xc0, 0xc0];
    let mut about = vec![1, 10, 0];
    about.resize(19, 0);
    about.extend(33_000u32.to_le_bytes());
    let mut port = Fake { descriptor: descriptor.to_vec(), ..Fake::new(&[], &[&about]) };
    let d = open(Family::LampArray, &mut port).unwrap();
    assert_eq!((d.leds(), d.gap()), (10, Duration::from_millis(50)));
    assert_eq!((bytes(&d.begin()), bytes(&d.end())), (vec![vec![7, 0]], vec![vec![7, 1]]));
    let f = bytes(&d.frame(&[[1, 2, 3]; 10]));
    assert_eq!((f.len(), &f[0][..7], &f[1][..7]), (2, &[5, 8, 0, 0, 0, 1, 0][..], &[5, 2, 1, 8, 0, 9, 0][..]));
    assert_eq!(f[1][19..27], [1, 2, 3, 255, 1, 2, 3, 255]);
}
#[test]
fn pictures() {
    let half = Light { brightness: 50, ..RED };
    assert_eq!(picture(&half, 3., 2), [[128, 0, 0]; 2]);
    assert_eq!(picture(&Light { effect: Effect::Off, ..RED }, 0., 1), [[0; 3]]);
    let breath = Light { effect: Effect::Breathing, ..RED };
    assert_eq!((picture(&breath, 0., 1)[0][0], picture(&breath, 2., 1)[0][0]), (0, 255));
    let bow = Light { effect: Effect::Cycle, ..RED };
    let p = picture(&bow, 0., 6);
    assert_eq!((p[0], p[2], p[4]), ([255, 0, 0], [0, 255, 0], [0, 0, 255]));
    // With few lights all of them turn together.
    assert_eq!(picture(&bow, 1., 2)[0], picture(&bow, 1., 2)[1]);
}
/// A rig with one Rival 3 whose reports are kept.
fn rig() -> (Rig, Fake) {
    let fake = Fake::default();
    let mut r = Rig::default();
    r.units.insert("a".into(), Unit::new("A".into(), info(1, 1, 0, 0, 0), Hand::Canvas(Box::new(fake.clone()), Box::new(Steel::Rival3))));
    (r, fake)
}
fn last(f: &Fake) -> Vec<u8> {
    let all = f.sent.lock().unwrap();
    all.iter().rev().find(|p| p[1] == 5).map(|p| p[4..7].to_vec()).unwrap_or_default()
}
#[test]
fn a_rest_ends_with_the_same_light() {
    let (mut r, f) = rig();
    r.dark(true);
    assert_eq!(r.step(), (Duration::from_secs(3600), false), "never touched, so left alone");
    r.dark(false);
    r.choose("a", Some(RED));
    r.step();
    let lit = last(&f);
    assert_ne!(lit, [0; 3]);
    let soon = |r: &mut Rig| {
        std::thread::sleep(Duration::from_millis(120));
        r.step();
    };
    r.dark(true);
    soon(&mut r);
    assert_eq!(last(&f), [0; 3]);
    r.dark(false);
    soon(&mut r);
    assert_eq!(last(&f), lit);
}
#[test]
fn untouched_devices_are_left_alone() {
    let (mut r, f) = rig();
    assert_eq!(r.step(), (Duration::from_secs(3600), false));
    r.paint(None, vec![]);
    r.step();
    r.rest();
    assert!(f.sent.lock().unwrap().is_empty());
}
#[test]
fn the_desk_passes_over_a_light_of_its_own() {
    let (mut r, f) = rig();
    let now = |r: &mut Rig| {
        r.units.values_mut().for_each(|u| u.next = Instant::now());
        r.step()
    };
    r.choose("a", Some(RED));
    now(&mut r);
    assert_eq!(last(&f), [255, 0, 0]);
    r.paint(Some(Light { color: [0, 9, 0], ..RED }), vec!["a".into()]);
    now(&mut r);
    assert_eq!(last(&f), [255, 0, 0]);
    r.paint(Some(Light { color: [0, 9, 0], ..RED }), vec![]);
    now(&mut r);
    assert_eq!(last(&f), [0, 9, 0]);
    r.paint(None, vec![]);
    now(&mut r);
    assert_eq!(last(&f), [255, 0, 0]);
    // Given back: the mouse is told once, then nothing more.
    r.choose("a", None);
    now(&mut r);
    assert_eq!(f.sent.lock().unwrap().last().unwrap(), &[0, 6, 0, 0]);
    let n = f.sent.lock().unwrap().len();
    assert_eq!(now(&mut r).0, Duration::from_secs(3600));
    assert_eq!(f.sent.lock().unwrap().len(), n);
}
#[test]
fn a_device_that_is_gone_is_not_asked_again() {
    let (mut r, f) = rig();
    r.choose("a", Some(RED));
    *f.broken.lock().unwrap() = true;
    assert!(r.step().1);
    assert!(r.list().is_empty());
    let n = f.sent.lock().unwrap().len();
    assert_eq!(r.step(), (Duration::from_secs(3600), false));
    assert_eq!(f.sent.lock().unwrap().len(), n);
}
#[test]
fn a_moving_light_is_handed_back_at_the_end() {
    let (mut r, f) = rig();
    r.choose("a", Some(Light { effect: Effect::Breathing, ..RED }));
    let (wait, _) = r.step();
    assert!(wait <= Duration::from_millis(66));
    r.rest();
    assert_eq!(f.sent.lock().unwrap().last().unwrap(), &[0, 6, 0, 0]);
}
