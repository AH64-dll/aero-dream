use crate::*;
use aero_math::Vec2;
use std::cell::RefCell;
use std::rc::Rc;

/// All packets on their way: when they arrive, for whom, from whom.
#[derive(Default)]
struct Air {
    now: f64,
    random: u64,
    /// Out of 100.
    loses: u64,
    late: f64,
    all: Vec<(f64, SocketAddr, SocketAddr, Vec<u8>)>,
    bytes: usize,
}

impl Air {
    fn dice(&mut self) -> u64 {
        self.random = self.random.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        self.random >> 33
    }
}

struct Lossy(Rc<RefCell<Air>>, SocketAddr);

impl Wire for Lossy {
    fn send(&mut self, to: SocketAddr, packet: &[u8]) {
        assert!(packet.len() <= PACKET + 40, "{} bytes", packet.len());
        let mut air = self.0.borrow_mut();
        air.bytes += packet.len();
        for copy in 0..2 {
            let (dice, wait) = (air.dice() % 100, air.dice() % 100);
            // Some come twice, and some overtake others.
            if if copy == 0 { dice >= air.loses } else { dice < 5 } {
                let at = air.now + air.late * (1.0 + wait as f64 / 100.0);
                air.all.push((at, to, self.1, packet.to_vec()));
            }
        }
    }

    fn receive(&mut self, into: &mut [u8]) -> Option<(SocketAddr, usize)> {
        let mut air = self.0.borrow_mut();
        let now = air.now;
        let i = air.all.iter().position(|p| p.1 == self.1 && p.0 <= now)?;
        let (_, _, from, packet) = air.all.remove(i);
        into[..packet.len()].copy_from_slice(&packet);
        Some((from, packet.len()))
    }
}

/// A game in which everything that ever happened matters.
#[derive(Clone, Default, PartialEq, Debug)]
struct Toy {
    sum: u32,
    presses: Vec<u32>,
    here: u32,
    acts: u32,
}

fn parts(toy: &Toy) -> Vec<u16> {
    vec![toy.sum as u16, (toy.sum >> 16) as u16]
}

impl Toy {
    fn play(&mut self, frame: &Frame) {
        self.here = (self.here | frame.came) & !frame.went;
        self.presses.resize(32, 0);
        for (player, input) in &frame.inputs {
            let look = (input.look.x * 20000.0).round() as i32 as u32;
            self.presses[*player as usize] = self.presses[*player as usize].wrapping_add(look);
            self.acts += input.acts.len() as u32;
            self.sum = self.sum.wrapping_mul(31).wrapping_add(look).wrapping_add(input.held ^ player << 9).wrapping_add(input.walk.x.to_bits());
        }
        self.sum = self.sum.rotate_left(5) ^ frame.number;
    }

    fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for w in [self.sum, self.here, self.acts].iter().chain(&self.presses) {
            out.extend_from_slice(&w.to_le_bytes());
        }
        // As if it were a large world, that can't be packed well.
        let mut x = self.sum | 1;
        for _ in 0..60_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            out.extend_from_slice(&x.to_le_bytes());
        }
        out
    }

    fn load(bytes: &[u8]) -> Toy {
        let w: Vec<u32> = bytes[..35 * 4].chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        Toy { sum: w[0], here: w[1], acts: w[2], presses: w[3..].to_vec() }
    }
}

fn at(n: u16) -> SocketAddr {
    SocketAddr::from(([10, 0, 0, n as u8], 6464))
}

struct Friend {
    net: Guest<Lossy>,
    toy: Toy,
    pressed: u32,
    states: u32,
}

/// Plays for so many ticks. Gives the host's game before each frame, by its number.
struct Party {
    air: Rc<RefCell<Air>>,
    host: Host<Lossy>,
    toy: Toy,
    past: Vec<Toy>,
    friends: Vec<Friend>,
    /// How often the friends were asked what of their presses is still to come, and how often it was right.
    foreseen: (u32, u32),
}

impl Party {
    fn new(loses: u64, late: f64) -> Party {
        let air = Rc::new(RefCell::new(Air { random: 7, loses, late, ..Air::default() }));
        let host = Host::new(Lossy(air.clone(), at(1)), 99, 5);
        let toy = Toy { presses: vec![0; 32], ..Toy::default() };
        Party { host, toy: toy.clone(), past: vec![toy], friends: Vec::new(), air, foreseen: (0, 0) }
    }

    fn join(&mut self, game: u64) {
        let own = at(2 + self.friends.len() as u16);
        self.friends.push(Friend { net: Guest::new(Lossy(self.air.clone(), own), at(1), game), toy: Toy::default(), pressed: 0, states: 0 });
    }

    fn play(&mut self, ticks: u32, presses: bool) {
        for _ in 0..ticks {
            self.air.borrow_mut().now += 1.0 / 60.0;
            let now = self.air.borrow().now;
            self.host.work(now);
            if self.host.wants_state() {
                self.host.give(&self.toy.save());
            }
            let check = self.host.wants_check().then(|| parts(&self.toy));
            let frame = self.host.next(Input { held: (now * 7.0) as u32, ..Input::default() }, check);
            assert_eq!(frame.number as usize, self.past.len());
            self.toy.play(&frame);
            self.past.push(self.toy.clone());
            for f in &mut self.friends {
                f.net.work(now);
                if let Some(state) = f.net.take_state() {
                    (f.toy, f.states) = (Toy::load(&state), f.states + 1);
                }
                if f.net.is_playing() {
                    let step = if presses { 1 + self.air.borrow_mut().dice() as u32 % 50 } else { 0 };
                    f.pressed += step;
                    let acts = if step == 7 { vec![1, 2, 3] } else { Vec::new() };
                    f.net.press(Input { look: Vec2::new(step as f32 / 20000.0, 0.0), walk: Vec2::new(0.5, 0.0), held: step & 3, acts });
                }
                let mut most = 1 + f.net.is_late() as u32 + (f.net.waiting() > 20) as u32 * 20;
                while let Some(number) = f.net.coming().filter(|_| most > 0) {
                    if number % CHECKS == 0 {
                        f.net.report(number, parts(&f.toy));
                    }
                    let frame = f.net.next().unwrap();
                    f.toy.play(&frame);
                    most -= 1;
                }
                // What it has pressed is in the game by now, or known to be on its way.
                if f.net.is_playing() && f.toy.presses.len() > 1 {
                    let coming: u32 = f.net.unseen().map(|i| (i.look.x * 20000.0).round() as u32).sum();
                    let sum = f.toy.presses[f.net.player() as usize].wrapping_add(coming);
                    self.foreseen.0 += 1;
                    self.foreseen.1 += (sum == f.pressed) as u32;
                }
            }
        }
    }

    /// Every friend has a game that the host once had. Gives how many ticks ago.
    fn ages(&self) -> Vec<usize> {
        self.friends.iter().map(|f| {
            let age = self.past.iter().rev().position(|t| *t == f.toy);
            age.unwrap_or_else(|| panic!("{:?} never was", f.toy.sum))
        }).collect()
    }
}

#[test]
fn all_have_the_same_game_on_a_bad_wire() {
    let mut p = Party::new(20, 0.04);
    p.play(100, true);
    assert_eq!(p.air.borrow().bytes, 0, "alone, nothing is sent");
    (0..3).for_each(|_| p.join(99));
    p.play(600, true);
    p.join(99);
    p.play(900, true);
    assert_eq!((p.host.players(), p.toy.here), (5, 0b11110));
    p.play(60, false);
    let ages = p.ages();
    assert!(ages.iter().all(|a| *a < 25), "{ages:?}");
    for f in &p.friends {
        let got = p.toy.presses[f.net.player() as usize];
        assert_eq!(got, f.pressed, "every press arrived once");
        assert_eq!(f.states, 1);
    }
    assert!(p.toy.acts > 30);
    // Packets that got lost make it a guess for a moment.
    let (asked, right) = p.foreseen;
    assert!(right * 100 > asked * 85, "{right} of {asked}");
    let mut p = Party::new(0, 0.05);
    p.join(99);
    p.play(400, true);
    assert!(p.foreseen.0 > 300 && p.foreseen.0 - p.foreseen.1 < 5, "{:?}", p.foreseen);
}

#[test]
fn a_changed_or_wrong_game_is_sent_again() {
    let mut p = Party::new(5, 0.01);
    (0..2).for_each(|_| p.join(99));
    p.play(300, true);
    // An edit at the host.
    p.toy.sum ^= 1;
    *p.past.last_mut().unwrap() = p.toy.clone();
    p.host.changed();
    p.play(200, true);
    p.ages();
    assert_eq!(p.friends[0].states, 2);
    // Something went wrong at a friend.
    p.friends[1].toy.sum ^= 4;
    p.play(400, true);
    p.ages();
    assert_eq!((p.friends[0].states, p.friends[1].states), (2, 3));
    let wrong = p.host.take_wrong();
    assert_eq!((wrong.len(), wrong[0].player, wrong[0].parts.first()), (1, 2, Some(&0)));
}

#[test]
fn who_leaves_or_falls_silent_is_gone() {
    let mut p = Party::new(0, 0.01);
    (0..3).for_each(|_| p.join(99));
    p.join(98);
    p.play(200, true);
    assert_eq!(p.toy.here, 0b1110);
    assert!(p.friends.pop().unwrap().net.ended().unwrap().contains("another game"));
    p.friends[0].net.close();
    p.friends.remove(0);
    p.play(20, true);
    assert_eq!(p.toy.here, 0b1100);
    p.friends.remove(0);
    p.play(700, true);
    assert_eq!((p.toy.here, p.host.players()), (0b1000, 2));
    p.host.close();
    (0..5).for_each(|_| p.air.borrow_mut().now += 1.0);
    let now = p.air.borrow().now;
    p.friends[0].net.work(now);
    assert_eq!(p.friends[0].net.ended(), Some("the host ended the game"));
    let mut lonely = Guest::new(Lossy(p.air.clone(), at(50)), at(51), 99);
    (0..13).for_each(|i| lonely.work(now + i as f64));
    assert!(lonely.ended().unwrap().contains("nobody plays"));
}

#[test]
fn quiet_players_cost_little() {
    let mut p = Party::new(0, 0.02);
    p.join(99);
    p.play(300, false);
    let before = p.air.borrow().bytes;
    p.play(600, false);
    let each_second = (p.air.borrow().bytes - before) / 10;
    assert!(each_second < 8000, "{each_second} bytes in a second");
}

#[test]
fn nonsense_does_no_harm() {
    let mut p = Party::new(0, 0.001);
    p.join(99);
    p.play(100, true);
    let mut air = p.air.borrow_mut();
    let known: Vec<Vec<u8>> = air.all.iter().map(|a| a.3.clone()).collect();
    for i in 0..20_000usize {
        let mut packet = known[i % known.len()].clone();
        for _ in 0..1 + air.dice() % 4 {
            let at = 16 + air.dice() as usize % packet.len().saturating_sub(16).max(1);
            if let Some(b) = packet.get_mut(at) {
                *b = air.dice() as u8;
            }
        }
        packet.truncate(air.dice() as usize % (packet.len() * 4) + 1);
        let now = air.now;
        air.all.push((now, at(1 + (i % 2) as u16), at(2 - (i % 2) as u16), packet));
    }
    drop(air);
    for _ in 0..40 {
        p.air.borrow_mut().now += 1.0 / 60.0;
        let now = p.air.borrow().now;
        p.host.work(now);
        if p.host.wants_state() {
            p.host.give(&p.toy.save());
        }
        p.host.next(Input::default(), None);
        p.friends[0].net.work(now);
        p.friends[0].net.take_state();
        while p.friends[0].net.next().is_some() {}
    }
}

#[test]
fn real_sockets_carry_it_too() {
    let (host, guest) = (Udp::open(0).unwrap(), Udp::open(0).unwrap());
    let to = address(&format!("127.0.0.1:{}", host.port())).unwrap();
    let (mut host, mut guest) = (Host::new(host, 1, 2), Guest::new(guest, to, 1));
    for i in 0..400 {
        let now = i as f64 * 0.015;
        host.work(now);
        if host.wants_state() {
            host.give(b"the state");
        }
        host.next(Input::default(), None);
        guest.work(now);
        if guest.take_state().is_some_and(|s| s == b"the state") && guest.is_playing() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("nothing came");
}
