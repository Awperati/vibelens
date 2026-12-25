use bevy::prelude::*;
const SPEED: f32 = 4.0;
/// The ship.
#[derive(Component)]
struct Ship { hull: i32, name: String }
enum Phase { Menu, Playing(u32) }
trait Hit { fn hit(&mut self, by: i32); }
impl Hit for Ship {
    fn hit(&mut self, by: i32) {
        self.hull -= by;
        if self.hull <= 0 { println!("{} exploded", self.name); return; }
    }
}
fn total(items: &[i32]) -> i32 {
    let mut sum = 0;
    for item in items.iter() { sum += item; }
    for i in 0..10 { step(i); }
    loop { sum += 1; if sum > 100 { break; } }
    while sum > 5 { sum -= 1; }
    let label = if sum > 3 { "big" } else { "small" };
    match phase {
        Phase::Menu => start(),
        Phase::Playing(level) if level > 3 => { boss(); }
        _ => {}
    }
    if let Some(ship) = ships.first() { ship.fly()?; }
    let list = vec![1, 2, 3];
    let ship = Ship { hull: 3, name: String::from("Ada") };
    let add = |a, b| a + b;
    sum
}
fn main() { App::new().add_systems(Update, total).run(); }
